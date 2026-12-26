use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use trix::{codegen, loader, semantic, Target};

fn print_help() {
    println!(
        "\
trix-wasm {} - Acelerador WebAssembly v1 para funções puras Trix

Uso:
  trix-wasm build <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap]
  trix-wasm run <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap]

Opções:
  --target=node | --target=web   Alvo de compilação JS (padrão: node)
  --no-sourcemap                 Desativa geração de source map (.mjs.map)
  -V, --version                  Exibe a versão
  -h, --help                     Exibe esta ajuda",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_target_value(value: &str) -> Result<Target, String> {
    match value {
        "node" => Ok(Target::Node),
        "web" => Ok(Target::Web),
        other => Err(format!(
            "Alvo inválido '{other}'. Valores permitidos: node, web."
        )),
    }
}

fn extract_target(args: &[String]) -> Result<(Target, Vec<String>), String> {
    let mut target = Target::Node;
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0;

    while i < args.len() {
        let arg = &args[i];
        if let Some(val) = arg.strip_prefix("--target=") {
            target = parse_target_value(val)?;
            i += 1;
        } else if arg == "--target" {
            let Some(val) = args.get(i + 1) else {
                return Err(
                    "Falta valor para '--target'. Valores permitidos: node, web.".to_string(),
                );
            };
            target = parse_target_value(val)?;
            i += 2;
        } else {
            rest.push(arg.clone());
            i += 1;
        }
    }

    Ok((target, rest))
}

fn extract_no_sourcemap(args: &[String]) -> (bool, Vec<String>) {
    let mut no_sourcemap = false;
    let mut rest = Vec::with_capacity(args.len());
    for arg in args {
        if arg == "--no-sourcemap" {
            no_sourcemap = true;
        } else {
            rest.push(arg.clone());
        }
    }
    (no_sourcemap, rest)
}

fn default_output_path(input_path: &str) -> String {
    let stem = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    format!("dist/{stem}.mjs")
}

fn wasm_output_path(output_path: &str) -> PathBuf {
    if let Some(stem) = output_path.strip_suffix(".mjs") {
        PathBuf::from(format!("{stem}.wasm"))
    } else {
        PathBuf::from(format!("{output_path}.wasm"))
    }
}

fn sourcemap_output_path(output_path: &str) -> PathBuf {
    PathBuf::from(format!("{output_path}.map"))
}

fn compile_file(input_path: &str, output_path: &str, target: Target, enable_sourcemap: bool) {
    let (program, source_map) = loader::load_program(input_path).unwrap_or_else(|e| {
        eprintln!("{}", e.message);
        std::process::exit(1);
    });

    let ctx = semantic::analyze_for_target(&program, target).unwrap_or_else(|errs| {
        for e in errs {
            eprintln!(
                "{}",
                source_map.format_structured_diagnostic(
                    "Erro semântico",
                    e.code,
                    e.span,
                    &e.message,
                    e.hint.as_deref(),
                )
            );
        }
        std::process::exit(1);
    });

    let artifact = trix_wasm::compile_to_wasm(&program, &ctx).unwrap_or_else(|err| {
        eprintln!("Erro ao gerar WebAssembly: {err}");
        std::process::exit(1);
    });

    let out_path = Path::new(output_path);
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    let (
        wasm_bytes_base64,
        wasm_functions,
        wasm_needs_oob_import,
        wasm_bridge_preamble,
        wasm_fn_wrappers,
    ) = match artifact {
        Some(art) => {
            let wasm_path = wasm_output_path(output_path);
            fs::write(&wasm_path, &art.bytes).unwrap_or_else(|e| {
                eprintln!("Erro ao escrever '{}': {e}", wasm_path.display());
                std::process::exit(1);
            });
            let wrappers = if art.fn_wrappers.is_empty() {
                None
            } else {
                Some(art.fn_wrappers)
            };
            (
                Some(art.base64),
                Some(art.functions),
                art.needs_oob_import,
                art.bridge_preamble,
                wrappers,
            )
        }
        None => (None, None, false, None, None),
    };

    let options = codegen::javascript::CodegenOptions {
        source_map: enable_sourcemap,
        generated_file: out_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string),
        output_dir: out_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or_else(|| Some(PathBuf::from("."))),
        loader_source_map: Some(&source_map),
        wasm_bytes_base64,
        wasm_functions,
        wasm_needs_oob_import,
        wasm_bridge_preamble,
        wasm_fn_wrappers,
    };

    let generated = codegen::javascript::generate_with_options(&program, &ctx, target, &options);

    fs::write(output_path, generated.code).unwrap_or_else(|e| {
        eprintln!("Erro ao escrever '{output_path}': {e}");
        std::process::exit(1);
    });

    if let Some(map_json) = generated.source_map {
        let map_path = sourcemap_output_path(output_path);
        fs::write(&map_path, map_json).unwrap_or_else(|e| {
            eprintln!("Erro ao escrever '{}': {e}", map_path.display());
            std::process::exit(1);
        });
    }
}

fn run_js(output_path: &str, enable_sourcemap: bool) -> i32 {
    let spawn_node = || {
        let mut cmd = Command::new("node");
        if enable_sourcemap {
            cmd.arg("--enable-source-maps");
        }
        cmd.arg(output_path)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
    };

    let spawn_bun = || {
        Command::new("bun")
            .arg(output_path)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
    };

    let status = match spawn_node() {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => spawn_bun().unwrap_or_else(|e2| {
            eprintln!("Erro ao executar runtime JS ('node' e 'bun' não encontrados): {e2}");
            std::process::exit(1);
        }),
        Err(e) => {
            eprintln!("Erro ao executar 'node {output_path}': {e}");
            std::process::exit(1);
        }
    };

    status.code().unwrap_or(1)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_help();
        std::process::exit(1);
    }

    match args[1].as_str() {
        "-V" | "--version" => {
            println!("trix-wasm {}", env!("CARGO_PKG_VERSION"));
        }
        "-h" | "--help" => {
            print_help();
        }
        "build" | "run" => {
            let is_run = args[1] == "run";
            let (no_sourcemap, after_sm) = extract_no_sourcemap(&args[2..]);
            let (target, rest) = extract_target(&after_sm).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
            if rest.is_empty() || rest.len() > 2 {
                eprintln!(
                    "Uso: trix-wasm {} <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap]",
                    args[1]
                );
                std::process::exit(1);
            }
            let input_path = &rest[0];
            let output_path = rest
                .get(1)
                .cloned()
                .unwrap_or_else(|| default_output_path(input_path));
            compile_file(input_path, &output_path, target, !no_sourcemap);
            if is_run {
                let code = run_js(&output_path, !no_sourcemap);
                std::process::exit(code);
            }
        }
        other => {
            eprintln!("Subcomando desconhecido '{other}'. Use 'trix-wasm --help'.");
            std::process::exit(1);
        }
    }
}
