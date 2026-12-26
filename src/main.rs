use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use trix::{codegen, dev_server, diagnostics, formatter, loader, semantic, Target};

fn print_help() {
    println!(
        "\
trix {} - Compilador e ferramentas da linguagem Trix

Uso:
  trix build <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]
                                         Compila o arquivo (e imports) em um bundle .mjs
  trix <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]
                                         Alias retrocompatível para 'trix build'
  trix run <arquivo.txr> [saida.mjs] [--no-sourcemap] [--wasm]
                                         Compila e executa o bundle com Node.js (fallback: Bun)
  trix dev <arquivo.txr> [--port <n>] [--no-sourcemap] [--wasm]
                                         Inicia servidor dev com target=web e live reload (padrão: 3000)
  trix lsp                               Inicia o servidor LSP (trix-lsp) via stdio
  trix desktop <arquivo.txr> [--title \"...\"] [--width 1024] [--height 720]
                                         Abre o app em janela desktop nativa (trix-desktop)
  trix package <arquivo.txr> [--name \"...\"] [--title \"...\"] [--width 1024] [--height 720] [--out <dir>] [--target appimage|dir]
                                         Empacota o projeto como aplicativo distribuível (trix-desktop)
  trix check [--target=node|--target=web] <arquivo.txr>
                                         Valida sintaxe e semântica sem gerar .mjs
  trix check --json [--target=node|--target=web] <arquivo.txr>
                                         Valida e emite diagnósticos em JSON determinístico
  trix fmt <arquivo.txr>                 Formata o arquivo in-place
  trix fmt --check <arquivo.txr>         Verifica formatação (exit 1 se divergir)
  trix fmt --stdin                       Lê código de stdin e escreve formatado em stdout

Opções:
  --target=node | --target=web           Alvo de compilação (padrão: node)
  --no-sourcemap                         Desativa geração de source map (.mjs.map)
  --wasm                                 Acelera funções puras escalares via WebAssembly (trix-wasm)
  --port <porta> | --port=<porta>        Porta do dev server (padrão: 3000)
  --title <texto>                        Título da janela em 'trix desktop' / 'trix package'
  --width <px> | --height <px>           Dimensões da janela em 'trix desktop' / 'trix package'
  --name <slug> | --out <dir>            Nome/slug e diretório de saída em 'trix package'
  -V, --version                          Exibe a versão da CLI
  -h, --help                             Exibe esta ajuda",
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

fn extract_port(args: &[String]) -> Result<(u16, Vec<String>), String> {
    let mut port: u16 = 3000;
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0;

    while i < args.len() {
        let arg = &args[i];
        if let Some(val) = arg.strip_prefix("--port=") {
            port = parse_port_value(val)?;
            i += 1;
        } else if arg == "--port" {
            let Some(val) = args.get(i + 1) else {
                return Err("Falta valor para '--port'. Informe uma porta entre 1 e 65535.".to_string());
            };
            port = parse_port_value(val)?;
            i += 2;
        } else {
            rest.push(arg.clone());
            i += 1;
        }
    }

    Ok((port, rest))
}

fn parse_port_value(val: &str) -> Result<u16, String> {
    let parsed: u16 = val
        .parse()
        .map_err(|_| format!("Porta inválida '{val}'. Informe um número entre 1 e 65535."))?;
    if parsed == 0 {
        return Err("Porta inválida '0'. Informe um número entre 1 e 65535.".to_string());
    }
    Ok(parsed)
}

fn default_output_path(input_path: &str) -> String {
    let stem = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    format!("dist/{stem}.mjs")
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

fn extract_wasm(args: &[String]) -> (bool, Vec<String>) {
    let mut wasm = false;
    let mut rest = Vec::with_capacity(args.len());
    for arg in args {
        if arg == "--wasm" {
            wasm = true;
        } else {
            rest.push(arg.clone());
        }
    }
    (wasm, rest)
}

fn sourcemap_output_path(output_path: &str) -> PathBuf {
    PathBuf::from(format!("{output_path}.map"))
}

fn load_and_analyze(
    input_path: &str,
    target: Target,
) -> (
    trix::parser::ast::Program,
    loader::SourceMap,
    semantic::SemanticContext,
) {
    // 1. Loader (grafo de imports + lexer + parser + SourceMap)
    let (program, source_map) = loader::load_program(input_path).unwrap_or_else(|e| {
        eprintln!("{}", e.message);
        std::process::exit(1);
    });

    // 2. Análise semântica (símbolos + tipos + pureza + alvo + retorno garantido + ciclos)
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

    (program, source_map, ctx)
}

fn compile_file(input_path: &str, output_path: &str, target: Target, enable_sourcemap: bool) {
    let (program, source_map, ctx) = load_and_analyze(input_path, target);

    // 3. Geração de JavaScript (com tree-shaking por alvo e Source Map v3 opcional)
    let out_path = Path::new(output_path);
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
        ..Default::default()
    };
    let generated = codegen::javascript::generate_with_options(&program, &ctx, target, &options);

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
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

fn emit_check_json_error(file: &str, message: String, hint: Option<&str>) -> ! {
    let diags = [diagnostics::Diagnostic {
        code: "E020".to_string(),
        file: file.to_string(),
        line: 1,
        column: 1,
        message,
        hint: hint.map(str::to_string),
    }];
    println!("{}", diagnostics::serialize_check_json(false, file, &diags));
    std::process::exit(1);
}

fn run_check_json(input_path: &str, target: Target) {
    let (program, source_map) = match loader::load_program(input_path) {
        Ok(loaded) => loaded,
        Err(e) => {
            let diags = if e.diagnostics.is_empty() {
                vec![diagnostics::Diagnostic {
                    code: "E020".to_string(),
                    file: input_path.to_string(),
                    line: 1,
                    column: 1,
                    message: e.message.clone(),
                    hint: None,
                }]
            } else {
                e.diagnostics
            };
            println!(
                "{}",
                diagnostics::serialize_check_json(false, input_path, &diags)
            );
            std::process::exit(1);
        }
    };

    if let Err(errs) = semantic::analyze_for_target(&program, target) {
        let diags: Vec<diagnostics::Diagnostic> = errs
            .iter()
            .map(|e| source_map.resolve_diagnostic(e.code, e.span, &e.message, e.hint.clone()))
            .collect();
        println!(
            "{}",
            diagnostics::serialize_check_json(false, input_path, &diags)
        );
        std::process::exit(1);
    }

    println!(
        "{}",
        diagnostics::serialize_check_json(true, input_path, &[])
    );
}

fn cmd_check(args: &[String]) {
    let json_mode = args.iter().any(|a| a == "--json");
    let (target, rest) = match extract_target(args) {
        Ok(parsed) => parsed,
        Err(msg) => {
            if json_mode {
                let file = args
                    .iter()
                    .find(|a| !a.starts_with('-') && a.ends_with(".txr"))
                    .map(String::as_str)
                    .unwrap_or("");
                emit_check_json_error(
                    file,
                    msg,
                    Some("Use '--target=node' ou '--target=web'."),
                );
            } else {
                eprintln!("{msg}");
                std::process::exit(1);
            }
        }
    };

    match rest.as_slice() {
        [flag, input_path] if flag == "--json" && !input_path.starts_with('-') => {
            run_check_json(input_path, target);
        }
        [input_path, flag] if flag == "--json" && !input_path.starts_with('-') => {
            run_check_json(input_path, target);
        }
        [input_path] if !input_path.starts_with('-') => {
            let _ = load_and_analyze(input_path, target);
            println!("OK: {input_path}");
        }
        _ => {
            if json_mode {
                let file = rest
                    .iter()
                    .find(|a| a.as_str() != "--json")
                    .map(String::as_str)
                    .unwrap_or("");
                emit_check_json_error(
                    file,
                    "Uso: trix check --json [--target=node|--target=web] <arquivo.txr>"
                        .to_string(),
                    Some("Informe exatamente um arquivo .txr."),
                );
            } else {
                eprintln!("Uso: trix check [--target=node|--target=web] <arquivo.txr>");
                eprintln!("     trix check --json [--target=node|--target=web] <arquivo.txr>");
            }
            std::process::exit(1);
        }
    }
}

fn cmd_build(args: &[String], usage: &str) {
    let (wasm, args) = extract_wasm(args);
    let (no_sourcemap, args) = extract_no_sourcemap(&args);
    let (target, rest) = extract_target(&args).unwrap_or_else(|msg| {
        eprintln!("{msg}");
        std::process::exit(1);
    });
    let Some(input_path) = rest.first() else {
        eprintln!("{usage}");
        std::process::exit(1);
    };
    if input_path.starts_with('-') || rest.len() > 2 {
        eprintln!("{usage}");
        std::process::exit(1);
    }
    if wasm {
        let mut forwarded = vec!["build".to_string(), input_path.clone()];
        if let Some(out) = rest.get(1) {
            forwarded.push(out.clone());
        }
        forwarded.push(match target {
            Target::Node => "--target=node".to_string(),
            Target::Web => "--target=web".to_string(),
        });
        if no_sourcemap {
            forwarded.push("--no-sourcemap".to_string());
        }
        run_companion_binary("trix-wasm", "crates/trix-wasm", &forwarded);
    }
    let output_path = rest
        .get(1)
        .cloned()
        .unwrap_or_else(|| default_output_path(input_path));
    compile_file(input_path, &output_path, target, !no_sourcemap);
    println!("Compilado com sucesso: {output_path}");
}

fn cmd_dev(args: &[String]) {
    let usage = "Uso: trix dev <arquivo.txr> [--port <porta>] [--no-sourcemap] [--wasm]";
    let (wasm, args) = extract_wasm(args);
    let (no_sourcemap, args) = extract_no_sourcemap(&args);
    let (port, rest) = extract_port(&args).unwrap_or_else(|msg| {
        eprintln!("{msg}");
        std::process::exit(1);
    });
    let [entry_path] = rest.as_slice() else {
        eprintln!("{usage}");
        std::process::exit(1);
    };
    if entry_path.starts_with('-') {
        eprintln!("{usage}");
        std::process::exit(1);
    }
    if let Err(err) = dev_server::run_dev_server_with_options(entry_path, port, no_sourcemap, wasm)
    {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn run_companion_binary(name: &str, crate_path: &str, args: &[String]) -> ! {
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    let candidate = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&exe_name)));

    let program = match candidate {
        Some(path) if path.is_file() => path,
        _ => Path::new(name).to_path_buf(),
    };

    let status = Command::new(&program)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    match status {
        Ok(s) => std::process::exit(s.code().unwrap_or(1)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("Erro: binário '{name}' não encontrado ao lado de 'trix' nem no PATH.");
            eprintln!("Instale com: cargo install --path {crate_path}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("Erro ao executar '{}': {e}", program.display());
            std::process::exit(1);
        }
    }
}

fn cmd_lsp(args: &[String]) {
    run_companion_binary("trix-lsp", "crates/trix-lsp", args);
}

fn cmd_desktop(args: &[String]) {
    run_companion_binary("trix-desktop", "crates/trix-desktop", args);
}

fn cmd_package(args: &[String]) {
    let mut forwarded = Vec::with_capacity(args.len() + 1);
    forwarded.push("--package".to_string());
    forwarded.extend_from_slice(args);
    run_companion_binary("trix-desktop", "crates/trix-desktop", &forwarded);
}

fn cmd_fmt(args: &[String]) {
    match args {
        [flag] if flag == "--stdin" => {
            let mut source = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut source) {
                eprintln!("Erro ao ler stdin: {e}");
                std::process::exit(1);
            }
            let formatted = formatter::format_source(&source).unwrap_or_else(|err| {
                eprintln!("{err}");
                std::process::exit(1);
            });
            if let Err(e) = io::stdout().write_all(formatted.as_bytes()) {
                eprintln!("Erro ao escrever stdout: {e}");
                std::process::exit(1);
            }
        }
        [flag, input_path] if flag == "--check" => {
            let source = fs::read_to_string(input_path).unwrap_or_else(|e| {
                eprintln!("Erro ao ler '{input_path}': {e}");
                std::process::exit(1);
            });
            let formatted = formatter::format_source(&source).unwrap_or_else(|err| {
                eprintln!("{err}");
                std::process::exit(1);
            });
            if formatted != source {
                eprintln!("Arquivo não está formatado: {input_path}");
                std::process::exit(1);
            }
        }
        [input_path] if !input_path.starts_with('-') => {
            let source = fs::read_to_string(input_path).unwrap_or_else(|e| {
                eprintln!("Erro ao ler '{input_path}': {e}");
                std::process::exit(1);
            });
            let formatted = formatter::format_source(&source).unwrap_or_else(|err| {
                eprintln!("{err}");
                std::process::exit(1);
            });
            if formatted != source {
                fs::write(input_path, formatted).unwrap_or_else(|e| {
                    eprintln!("Erro ao escrever '{input_path}': {e}");
                    std::process::exit(1);
                });
                println!("Formatado: {input_path}");
            }
        }
        _ => {
            eprintln!("Uso: trix fmt <arquivo.txr>");
            eprintln!("     trix fmt --check <arquivo.txr>");
            eprintln!("     trix fmt --stdin");
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Uso: trix build <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]");
        eprintln!("     trix run <arquivo.txr> [saida.mjs] [--no-sourcemap] [--wasm]");
        eprintln!("     trix dev <arquivo.txr> [--port <porta>] [--no-sourcemap] [--wasm]");
        eprintln!("     trix lsp");
        eprintln!("     trix desktop <arquivo.txr> [--title \"...\"] [--width 1024] [--height 720]");
        eprintln!("     trix package <arquivo.txr> [--name \"...\"] [--title \"...\"] [--width 1024] [--height 720] [--out <dir>] [--target appimage|dir]");
        eprintln!("     trix check [--json] [--target=node|--target=web] <arquivo.txr>");
        eprintln!("     trix fmt [--check | --stdin] [arquivo.txr]");
        eprintln!("     trix --help | --version");
        std::process::exit(1);
    }

    match args[1].as_str() {
        "-V" | "--version" => {
            println!("trix {}", env!("CARGO_PKG_VERSION"));
        }
        "-h" | "--help" => {
            print_help();
        }
        "check" => {
            cmd_check(&args[2..]);
        }
        "build" => {
            cmd_build(
                &args[2..],
                "Uso: trix build <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]",
            );
        }
        "run" => {
            let usage = "Uso: trix run <arquivo.txr> [saida.mjs] [--no-sourcemap] [--wasm]";
            let (wasm, args_no_wasm) = extract_wasm(&args[2..]);
            let (no_sourcemap, rest) = extract_no_sourcemap(&args_no_wasm);
            let Some(input_path) = rest.first() else {
                eprintln!("{usage}");
                std::process::exit(1);
            };
            if input_path.starts_with('-') || rest.len() > 2 {
                eprintln!("{usage}");
                std::process::exit(1);
            }
            if wasm {
                let mut forwarded = vec!["run".to_string(), input_path.clone()];
                if let Some(out) = rest.get(1) {
                    forwarded.push(out.clone());
                }
                if no_sourcemap {
                    forwarded.push("--no-sourcemap".to_string());
                }
                run_companion_binary("trix-wasm", "crates/trix-wasm", &forwarded);
            }
            let output_path = rest
                .get(1)
                .cloned()
                .unwrap_or_else(|| default_output_path(input_path));
            let enable_sourcemap = !no_sourcemap;
            compile_file(input_path, &output_path, Target::Node, enable_sourcemap);
            std::process::exit(run_js(&output_path, enable_sourcemap));
        }
        "dev" => {
            cmd_dev(&args[2..]);
        }
        "lsp" => {
            cmd_lsp(&args[2..]);
        }
        "desktop" => {
            cmd_desktop(&args[2..]);
        }
        "package" => {
            cmd_package(&args[2..]);
        }
        "fmt" => {
            cmd_fmt(&args[2..]);
        }
        flag if flag.starts_with('-') => {
            eprintln!("Opção desconhecida: {flag}");
            eprintln!("Use 'trix --help' para ver os comandos disponíveis.");
            std::process::exit(1);
        }
        _input_path => {
            cmd_build(
                &args[1..],
                "Uso: trix <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]",
            );
        }
    }
}
