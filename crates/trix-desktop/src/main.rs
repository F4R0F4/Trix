mod compiler;
mod icon;
mod ipc;
mod package;
mod protocol;

use ipc::IpcCommand;
use serde_json::json;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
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

#[derive(Debug)]
enum CliMode {
    RunSource {
        entry: PathBuf,
        title: Option<String>,
        width: Option<f64>,
        height: Option<f64>,
    },
    RunPackaged {
        resources_dir: PathBuf,
        manifest_path: PathBuf,
        title: Option<String>,
        width: Option<f64>,
        height: Option<f64>,
    },
    Package(package::PackageConfig),
}

fn print_help() {
    println!("trix-desktop {}", env!("CARGO_PKG_VERSION"));
    println!("Casca desktop nativa (WebView) para projetos Trix (--target=web)");
    println!();
    println!("Uso:");
    println!("  trix-desktop <arquivo.txr> [--title \"...\"] [--width 1024] [--height 720]");
    println!("  trix-desktop --resources <dir> [--title \"...\"] [--width 1024] [--height 720]");
    println!("  trix-desktop --package <arquivo.txr> [--name \"...\"] [--title \"...\"] [--width 1024] [--height 720] [--out <dir>] [--target dir|appimage]");
    println!();
    println!("Opções:");
    println!("  --package              Empacota o projeto em bundle distribuível");
    println!("  --resources <dir>      Executa bundle empacotado servindo <dir> sem recompilar");
    println!("  --name <slug>          Nome/slug do app empacotado");
    println!("  --out <dir>            Diretório de saída do empacotamento (padrão: <projeto>/bundle)");
    println!("  --target <alvo>        Alvo de empacotamento: dir | appimage (padrão: dir)");
    println!("  --title <texto>        Título inicial da janela");
    println!("  --width <px>           Largura lógica inicial (padrão: 1024)");
    println!("  --height <px>          Altura lógica inicial (padrão: 720)");
    println!("  -h, --help             Exibe esta ajuda");
    println!("  -V, --version          Exibe a versão");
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

fn next_flag_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("Faltando valor após {flag}"))
}

fn detect_adjacent_bundle(exe_dir: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let dir = exe_dir?;
    let manifest = dir.join(package::MANIFEST_FILE);
    let resources = dir.join("resources");
    if manifest.is_file() && resources.is_dir() {
        Some((resources, manifest))
    } else {
        None
    }
}

fn manifest_path_for_resources(resources_dir: &Path) -> PathBuf {
    resources_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(package::MANIFEST_FILE))
        .unwrap_or_else(|| PathBuf::from(package::MANIFEST_FILE))
}

fn parse_args_with_exe_dir(
    args: &[String],
    exe_dir: Option<&Path>,
) -> Result<Option<CliMode>, String> {
    let mut package_mode = false;
    let mut entry: Option<PathBuf> = None;
    let mut resources_dir: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut title: Option<String> = None;
    let mut width: Option<f64> = None;
    let mut height: Option<f64> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut target: Option<package::PackageTarget> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            print_help();
            return Ok(None);
        } else if arg == "-V" || arg == "--version" {
            println!("trix-desktop {}", env!("CARGO_PKG_VERSION"));
            return Ok(None);
        } else if arg == "--package" {
            package_mode = true;
        } else if let Some(val) = arg.strip_prefix("--package=") {
            package_mode = true;
            if entry.is_some() {
                return Err(format!("Argumento de entrada duplicado: '{val}'"));
            }
            entry = Some(PathBuf::from(val));
        } else if arg == "--resources" {
            resources_dir = Some(PathBuf::from(next_flag_value(args, &mut i, "--resources")?));
        } else if let Some(val) = arg.strip_prefix("--resources=") {
            resources_dir = Some(PathBuf::from(val));
        } else if arg == "--name" {
            name = Some(next_flag_value(args, &mut i, "--name")?.to_string());
        } else if let Some(val) = arg.strip_prefix("--name=") {
            name = Some(val.to_string());
        } else if arg == "--out" {
            out_dir = Some(PathBuf::from(next_flag_value(args, &mut i, "--out")?));
        } else if let Some(val) = arg.strip_prefix("--out=") {
            out_dir = Some(PathBuf::from(val));
        } else if arg == "--target" {
            target = Some(package::PackageTarget::parse(next_flag_value(
                args, &mut i, "--target",
            )?)?);
        } else if let Some(val) = arg.strip_prefix("--target=") {
            target = Some(package::PackageTarget::parse(val)?);
        } else if arg == "--title" {
            title = Some(next_flag_value(args, &mut i, "--title")?.to_string());
        } else if let Some(val) = arg.strip_prefix("--title=") {
            title = Some(val.to_string());
        } else if arg == "--width" {
            width = Some(parse_dimension(
                "--width",
                next_flag_value(args, &mut i, "--width")?,
            )?);
        } else if let Some(val) = arg.strip_prefix("--width=") {
            width = Some(parse_dimension("--width", val)?);
        } else if arg == "--height" {
            height = Some(parse_dimension(
                "--height",
                next_flag_value(args, &mut i, "--height")?,
            )?);
        } else if let Some(val) = arg.strip_prefix("--height=") {
            height = Some(parse_dimension("--height", val)?);
        } else if arg.starts_with('-') {
            return Err(format!("Flag desconhecida: '{arg}'"));
        } else if entry.is_none() {
            entry = Some(PathBuf::from(arg));
        } else {
            return Err(format!("Argumento posicional inesperado: '{arg}'"));
        }
        i += 1;
    }

    if package_mode {
        if resources_dir.is_some() {
            return Err("Não combine '--package' com '--resources'.".to_string());
        }
        let entry = entry.ok_or_else(|| {
            "Informe um arquivo .txr para empacotar. Use --help para ver as opções.".to_string()
        })?;
        return Ok(Some(CliMode::Package(package::PackageConfig {
            entry,
            name,
            title,
            width: width.unwrap_or(package::DEFAULT_WIDTH),
            height: height.unwrap_or(package::DEFAULT_HEIGHT),
            out_dir,
            target: target.unwrap_or(package::PackageTarget::Dir),
        })));
    }

    if name.is_some() || out_dir.is_some() || target.is_some() {
        return Err("As flags '--name', '--out' e '--target' exigem '--package'.".to_string());
    }

    if let Some(res_dir) = resources_dir {
        if entry.is_some() {
            return Err("Não informe arquivo .txr ao usar '--resources'.".to_string());
        }
        let manifest_path = manifest_path_for_resources(&res_dir);
        return Ok(Some(CliMode::RunPackaged {
            resources_dir: res_dir,
            manifest_path,
            title,
            width,
            height,
        }));
    }

    if let Some(entry) = entry {
        return Ok(Some(CliMode::RunSource {
            entry,
            title,
            width,
            height,
        }));
    }

    if let Some((res_dir, manifest_path)) = detect_adjacent_bundle(exe_dir) {
        return Ok(Some(CliMode::RunPackaged {
            resources_dir: res_dir,
            manifest_path,
            title,
            width,
            height,
        }));
    }

    Err("Informe um arquivo .txr. Use --help para ver as opções.".to_string())
}

fn default_title_for_entry(entry: &Path) -> String {
    entry
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Trix Desktop".to_string())
}

fn run_webview_window(
    protocol_root: PathBuf,
    entry_html: &str,
    title: &str,
    width: f64,
    height: f64,
    app_identity: Option<(&str, &str)>,
) {
    let data_dir = ipc::default_data_dir();
    #[cfg(target_os = "linux")]
    {
        if let Some((app_id, app_name)) = app_identity {
            icon::set_linux_program_identity_for(app_id, app_name);
        } else {
            icon::ensure_linux_desktop_integration();
            icon::set_linux_program_identity();
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app_identity;

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_window_icon(icon::window_icon())
        .build(&event_loop)
        .unwrap_or_else(|e| {
            eprintln!("Erro ao criar janela nativa: {e}");
            std::process::exit(1);
        });

    let start_url = format!(
        "trix://localhost/{}",
        entry_html.trim_start_matches('/')
    );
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
        .with_url(&start_url);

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));

    let mode = match parse_args_with_exe_dir(&args, exe_dir.as_deref()) {
        Ok(Some(m)) => m,
        Ok(None) => return,
        Err(err) => {
            eprintln!("Erro: {err}");
            std::process::exit(1);
        }
    };

    match mode {
        CliMode::Package(cfg) => match package::run_package(&cfg) {
            Ok(path) => {
                println!("Pacote gerado com sucesso: {}", path.display());
            }
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
        CliMode::RunPackaged {
            resources_dir,
            manifest_path,
            title,
            width,
            height,
        } => {
            if !resources_dir.is_dir() {
                eprintln!(
                    "Erro: diretório de recursos não encontrado: '{}'",
                    resources_dir.display()
                );
                std::process::exit(1);
            }
            let manifest = if manifest_path.is_file() {
                match package::load_manifest(&manifest_path) {
                    Ok(m) => Some(m),
                    Err(err) => {
                        eprintln!("Erro: {err}");
                        std::process::exit(1);
                    }
                }
            } else {
                None
            };
            let app_id = manifest
                .as_ref()
                .map(|m| m.name.as_str())
                .unwrap_or("trix-app");
            let final_title = title.unwrap_or_else(|| {
                manifest
                    .as_ref()
                    .map(|m| m.title.clone())
                    .unwrap_or_else(|| "Trix Desktop".to_string())
            });
            let final_width = width.unwrap_or_else(|| {
                manifest
                    .as_ref()
                    .map(|m| m.width)
                    .unwrap_or(package::DEFAULT_WIDTH)
            });
            let final_height = height.unwrap_or_else(|| {
                manifest
                    .as_ref()
                    .map(|m| m.height)
                    .unwrap_or(package::DEFAULT_HEIGHT)
            });
            let entry_html = manifest
                .as_ref()
                .map(|m| m.entry.as_str())
                .unwrap_or(package::DEFAULT_ENTRY_HTML);

            run_webview_window(
                resources_dir,
                entry_html,
                &final_title,
                final_width,
                final_height,
                Some((app_id, &final_title)),
            );
        }
        CliMode::RunSource {
            entry,
            title,
            width,
            height,
        } => {
            let (project_root, output_path) = match compiler::compile_entry_web(&entry) {
                Ok(paths) => paths,
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            };

            println!(
                "trix-desktop: compilado '{}' -> '{}'",
                entry.display(),
                output_path.display()
            );

            let final_title = title.unwrap_or_else(|| default_title_for_entry(&entry));
            run_webview_window(
                project_root,
                package::DEFAULT_ENTRY_HTML,
                &final_title,
                width.unwrap_or(package::DEFAULT_WIDTH),
                height.unwrap_or(package::DEFAULT_HEIGHT),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_source_mode_flags() {
        let mode = parse_args_with_exe_dir(
            &s(&["app.txr", "--title", "Oi", "--width=800", "--height", "600"]),
            None,
        )
        .unwrap()
        .unwrap();

        match mode {
            CliMode::RunSource {
                entry,
                title,
                width,
                height,
            } => {
                assert_eq!(entry, PathBuf::from("app.txr"));
                assert_eq!(title.as_deref(), Some("Oi"));
                assert_eq!(width, Some(800.0));
                assert_eq!(height, Some(600.0));
            }
            other => panic!("expected RunSource, got {other:?}"),
        }
    }

    #[test]
    fn parses_package_mode_flags() {
        let mode = parse_args_with_exe_dir(
            &s(&[
                "--package",
                "app.txr",
                "--name",
                "My App",
                "--title=Title",
                "--width",
                "900",
                "--height=500",
                "--out",
                "out_dir",
                "--target",
                "appimage",
            ]),
            None,
        )
        .unwrap()
        .unwrap();

        match mode {
            CliMode::Package(cfg) => {
                assert_eq!(cfg.entry, PathBuf::from("app.txr"));
                assert_eq!(cfg.name.as_deref(), Some("My App"));
                assert_eq!(cfg.title.as_deref(), Some("Title"));
                assert_eq!(cfg.width, 900.0);
                assert_eq!(cfg.height, 500.0);
                assert_eq!(cfg.out_dir, Some(PathBuf::from("out_dir")));
                assert_eq!(cfg.target, package::PackageTarget::AppImage);
            }
            other => panic!("expected Package, got {other:?}"),
        }
    }

    #[test]
    fn parses_explicit_resources_and_autodetects_adjacent_bundle() {
        let explicit = parse_args_with_exe_dir(
            &s(&["--resources", "/opt/app/resources", "--title", "Override"]),
            None,
        )
        .unwrap()
        .unwrap();

        match explicit {
            CliMode::RunPackaged {
                resources_dir,
                manifest_path,
                title,
                width,
                height,
            } => {
                assert_eq!(resources_dir, PathBuf::from("/opt/app/resources"));
                assert_eq!(manifest_path, PathBuf::from("/opt/app/trix-app.json"));
                assert_eq!(title.as_deref(), Some("Override"));
                assert_eq!(width, None);
                assert_eq!(height, None);
            }
            other => panic!("expected RunPackaged, got {other:?}"),
        }

        let dir = unique_temp_dir("trix_desktop_autodetect");
        fs::create_dir_all(dir.join("resources")).unwrap();
        fs::write(dir.join("trix-app.json"), "{}").unwrap();

        let detected = parse_args_with_exe_dir(&[], Some(&dir)).unwrap().unwrap();
        match detected {
            CliMode::RunPackaged {
                resources_dir,
                manifest_path,
                ..
            } => {
                assert_eq!(resources_dir, dir.join("resources"));
                assert_eq!(manifest_path, dir.join("trix-app.json"));
            }
            other => panic!("expected RunPackaged, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
        assert!(parse_args_with_exe_dir(&[], None).is_err());
    }
}
