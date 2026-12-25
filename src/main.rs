use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use trix::{codegen, diagnostics, formatter, loader, semantic};

fn print_help() {
    println!(
        "\
trix {} - Compilador e ferramentas da linguagem Trix

Uso:
  trix build <arquivo.txr> [saida.mjs]   Compila o arquivo (e imports) em um bundle .mjs
  trix <arquivo.txr> [saida.mjs]         Alias retrocompatível para 'trix build'
  trix run <arquivo.txr> [saida.mjs]     Compila e executa o bundle com Node.js (fallback: Bun)
  trix check <arquivo.txr>               Valida sintaxe e semântica sem gerar .mjs
  trix check --json <arquivo.txr>        Valida e emite diagnósticos em JSON determinístico
  trix fmt <arquivo.txr>                 Formata o arquivo in-place
  trix fmt --check <arquivo.txr>         Verifica formatação (exit 1 se divergir)
  trix fmt --stdin                       Lê código de stdin e escreve formatado em stdout

Opções:
  -V, --version                          Exibe a versão da CLI
  -h, --help                             Exibe esta ajuda",
        env!("CARGO_PKG_VERSION")
    );
}

fn default_output_path(input_path: &str) -> String {
    let stem = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    format!("dist/{stem}.mjs")
}

fn load_and_analyze(input_path: &str) -> (trix::parser::ast::Program, semantic::SemanticContext) {
    // 1. Loader (grafo de imports + lexer + parser + SourceMap)
    let (program, source_map) = loader::load_program(input_path).unwrap_or_else(|e| {
        eprintln!("{}", e.message);
        std::process::exit(1);
    });

    // 2. Análise semântica (símbolos + tipos + pureza + retorno garantido + ciclos)
    let ctx = semantic::analyze(&program).unwrap_or_else(|errs| {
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

    (program, ctx)
}

fn compile_file(input_path: &str, output_path: &str) {
    let (program, ctx) = load_and_analyze(input_path);

    // 3. Geração de JavaScript
    let js = codegen::javascript::generate(&program, &ctx);

    if let Some(parent) = Path::new(output_path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(output_path, js).unwrap_or_else(|e| {
        eprintln!("Erro ao escrever '{output_path}': {e}");
        std::process::exit(1);
    });
}

fn run_js(output_path: &str) -> i32 {
    let spawn = |runtime: &str| {
        Command::new(runtime)
            .arg(output_path)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
    };

    let status = match spawn("node") {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => spawn("bun").unwrap_or_else(|e2| {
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

fn run_check_json(input_path: &str) {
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

    if let Err(errs) = semantic::analyze(&program) {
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
    match args {
        [flag, input_path] if flag == "--json" => {
            run_check_json(input_path);
        }
        [input_path, flag] if flag == "--json" => {
            run_check_json(input_path);
        }
        [input_path] if !input_path.starts_with('-') => {
            let _ = load_and_analyze(input_path);
            println!("OK: {input_path}");
        }
        _ => {
            if args.iter().any(|a| a == "--json") {
                let file = args
                    .iter()
                    .find(|a| a.as_str() != "--json")
                    .map(String::as_str)
                    .unwrap_or("");
                let diags = [diagnostics::Diagnostic {
                    code: "E020".to_string(),
                    file: file.to_string(),
                    line: 1,
                    column: 1,
                    message: "Uso: trix check --json <arquivo.txr>".to_string(),
                    hint: Some("Informe exatamente um arquivo .txr.".to_string()),
                }];
                println!("{}", diagnostics::serialize_check_json(false, file, &diags));
            } else {
                eprintln!("Uso: trix check <arquivo.txr>");
                eprintln!("     trix check --json <arquivo.txr>");
            }
            std::process::exit(1);
        }
    }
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
        eprintln!("Uso: trix build <arquivo.txr> [saida.mjs]");
        eprintln!("     trix run <arquivo.txr> [saida.mjs]");
        eprintln!("     trix check [--json] <arquivo.txr>");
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
            let Some(input_path) = args.get(2) else {
                eprintln!("Uso: trix build <arquivo.txr> [saida.mjs]");
                std::process::exit(1);
            };
            if args.len() > 4 {
                eprintln!("Uso: trix build <arquivo.txr> [saida.mjs]");
                std::process::exit(1);
            }
            let output_path = args
                .get(3)
                .cloned()
                .unwrap_or_else(|| default_output_path(input_path));
            compile_file(input_path, &output_path);
            println!("Compilado com sucesso: {output_path}");
        }
        "run" => {
            let Some(input_path) = args.get(2) else {
                eprintln!("Uso: trix run <arquivo.txr> [saida.mjs]");
                std::process::exit(1);
            };
            if args.len() > 4 {
                eprintln!("Uso: trix run <arquivo.txr> [saida.mjs]");
                std::process::exit(1);
            }
            let output_path = args
                .get(3)
                .cloned()
                .unwrap_or_else(|| default_output_path(input_path));
            compile_file(input_path, &output_path);
            std::process::exit(run_js(&output_path));
        }
        "fmt" => {
            cmd_fmt(&args[2..]);
        }
        flag if flag.starts_with('-') => {
            eprintln!("Opção desconhecida: {flag}");
            eprintln!("Use 'trix --help' para ver os comandos disponíveis.");
            std::process::exit(1);
        }
        input_path => {
            if args.len() > 3 {
                eprintln!("Uso: trix <arquivo.txr> [saida.mjs]");
                std::process::exit(1);
            }
            let output_path = args
                .get(2)
                .cloned()
                .unwrap_or_else(|| default_output_path(input_path));
            compile_file(input_path, &output_path);
            println!("Compilado com sucesso: {output_path}");
        }
    }
}
