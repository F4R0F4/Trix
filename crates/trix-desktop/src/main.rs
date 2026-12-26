mod compiler;
mod icon;
mod ipc;
mod protocol;

use ipc::IpcCommand;
use serde_json::json;
use std::borrow::Cow;
use std::path::PathBuf;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::Response;
use wry::WebViewBuilder;

#[derive(Debug)]
enum UserEvent {
    Ipc(IpcCommand),
}

struct CliConfig {
    entry: PathBuf,
    title: String,
    width: f64,
    height: f64,
}

fn print_help() {
    println!("trix-desktop {}", env!("CARGO_PKG_VERSION"));
    println!("Casca desktop nativa (WebView) para projetos Trix (--target=web)");
    println!();
    println!("Uso:");
    println!("  trix-desktop <arquivo.txr> [--title \"...\"] [--width 1024] [--height 720]");
    println!();
    println!("Opções:");
    println!("  --title <texto>    Título inicial da janela");
    println!("  --width <px>       Largura lógica inicial (padrão: 1024)");
    println!("  --height <px>      Altura lógica inicial (padrão: 720)");
    println!("  -h, --help         Exibe esta ajuda");
    println!("  -V, --version      Exibe a versão");
}

fn parse_dimension(flag: &str, raw: &str) -> Result<f64, String> {
    let val: f64 = raw
        .parse()
        .map_err(|_| format!("Valor inválido para {flag}: '{raw}'"))?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("{flag} deve ser um número positivo, recebido '{raw}'"));
    }
    Ok(val)
}

fn parse_args(args: &[String]) -> Result<Option<CliConfig>, String> {
    if args.is_empty() {
        return Err("Informe um arquivo .txr. Use --help para ver as opções.".to_string());
    }

    let mut entry: Option<PathBuf> = None;
    let mut title: Option<String> = None;
    let mut width: f64 = 1024.0;
    let mut height: f64 = 720.0;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            print_help();
            return Ok(None);
        } else if arg == "-V" || arg == "--version" {
            println!("trix-desktop {}", env!("CARGO_PKG_VERSION"));
            return Ok(None);
        } else if arg == "--title" {
            i += 1;
            let val = args
                .get(i)
                .ok_or_else(|| "Faltando valor após --title".to_string())?;
            title = Some(val.clone());
        } else if let Some(val) = arg.strip_prefix("--title=") {
            title = Some(val.to_string());
        } else if arg == "--width" {
            i += 1;
            let val = args
                .get(i)
                .ok_or_else(|| "Faltando valor após --width".to_string())?;
            width = parse_dimension("--width", val)?;
        } else if let Some(val) = arg.strip_prefix("--width=") {
            width = parse_dimension("--width", val)?;
        } else if arg == "--height" {
            i += 1;
            let val = args
                .get(i)
                .ok_or_else(|| "Faltando valor após --height".to_string())?;
            height = parse_dimension("--height", val)?;
        } else if let Some(val) = arg.strip_prefix("--height=") {
            height = parse_dimension("--height", val)?;
        } else if arg.starts_with('-') {
            return Err(format!("Flag desconhecida: '{arg}'"));
        } else if entry.is_none() {
            entry = Some(PathBuf::from(arg));
        } else {
            return Err(format!("Argumento posicional inesperado: '{arg}'"));
        }
        i += 1;
    }

    let entry = entry.ok_or_else(|| {
        "Informe um arquivo .txr. Use --help para ver as opções.".to_string()
    })?;

    let default_title = entry
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Trix Desktop".to_string());

    Ok(Some(CliConfig {
        entry,
        title: title.unwrap_or(default_title),
        width,
        height,
    }))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = match parse_args(&args) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return,
        Err(err) => {
            eprintln!("Erro: {err}");
            std::process::exit(1);
        }
    };

    let (project_root, output_path) = match compiler::compile_entry_web(&config.entry) {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };

    println!(
        "trix-desktop: compilado '{}' -> '{}'",
        config.entry.display(),
        output_path.display()
    );

    let data_dir = ipc::default_data_dir();
    #[cfg(target_os = "linux")]
    {
        icon::ensure_linux_desktop_integration();
        icon::set_linux_program_identity();
    }
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(&config.title)
        .with_inner_size(LogicalSize::new(config.width, config.height))
        .with_window_icon(icon::window_icon())
        .build(&event_loop)
        .unwrap_or_else(|e| {
            eprintln!("Erro ao criar janela nativa: {e}");
            std::process::exit(1);
        });

    let protocol_root = project_root.clone();
    let builder = WebViewBuilder::new()
        .with_custom_protocol("trix".into(), move |_webview_id, request| {
            let uri = request.uri().to_string();
            let (status, mime, body) = protocol::serve_asset(&protocol_root, &uri);
            Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .header("Cache-Control", "no-store")
                .body(Cow::Owned(body))
                .unwrap_or_else(|_| {
                    Response::builder()
                        .status(500)
                        .header("Content-Type", "text/plain; charset=utf-8")
                        .header("Cache-Control", "no-store")
                        .body(Cow::Owned(b"500 Internal Server Error".to_vec()))
                        .expect("static 500 response")
                })
        })
        .with_initialization_script(ipc::INIT_SCRIPT)
        .with_ipc_handler(move |request| match ipc::parse_command(request.body()) {
            Ok(cmd) => {
                let _ = proxy.send_event(UserEvent::Ipc(cmd));
            }
            Err(err) => {
                eprintln!("trix-desktop IPC: {err}");
            }
        })
        .with_devtools(cfg!(debug_assertions))
        .with_url("trix://localhost/index.html");

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().unwrap_or_else(|| {
            eprintln!("Erro: não foi possível obter contêiner GTK da janela.");
            std::process::exit(1);
        });
        builder.build_gtk(vbox)
    }
    .unwrap_or_else(|e| {
        eprintln!("Erro ao inicializar WebView: {e}");
        std::process::exit(1);
    });

    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window).unwrap_or_else(|e| {
        eprintln!("Erro ao inicializar WebView: {e}");
        std::process::exit(1);
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::Ipc(cmd)) => match cmd {
                IpcCommand::SetTitle { title } => {
                    window.set_title(&title);
                }
                IpcCommand::Close => {
                    *control_flow = ControlFlow::Exit;
                }
                IpcCommand::StorageSave { req_id, key, value } => {
                    let script = match ipc::storage_save(&data_dir, &key, &value) {
                        Ok(()) => ipc::build_resolve_script(req_id, true, &json!(true)),
                        Err(err) => ipc::build_resolve_script(req_id, false, &json!(err)),
                    };
                    let _ = webview.evaluate_script(&script);
                }
                IpcCommand::StorageLoad { req_id, key } => {
                    let script = match ipc::storage_load(&data_dir, &key) {
                        Ok(Some(val)) => ipc::build_resolve_script(req_id, true, &json!(val)),
                        Ok(None) => ipc::build_resolve_script(req_id, true, &json!(null)),
                        Err(err) => ipc::build_resolve_script(req_id, false, &json!(err)),
                    };
                    let _ = webview.evaluate_script(&script);
                }
            },
            _ => {}
        }
    });
}
