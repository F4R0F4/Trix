use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use trix::{codegen, diagnostics, lexer, parser, semantic};

fn default_output_path(input_path: &str) -> String {
    let stem = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    format!("dist/{stem}.mjs")
}

fn compile_file(input_path: &str, output_path: &str) {
    let source = fs::read_to_string(input_path).unwrap_or_else(|e| {
        eprintln!("Erro ao ler '{input_path}': {e}");
        std::process::exit(1);
    });

    // 1. Lexer
    let tokens = lexer::Lexer::new(&source).tokenize().unwrap_or_else(|e| {
        eprintln!(
            "{}",
            diagnostics::format_diagnostic("Erro léxico", &source, e.span, &e.message)
        );
        std::process::exit(1);
    });

    // 2. Parser
    let program = parser::parser::Parser::new(tokens)
        .parse_program()
        .unwrap_or_else(|e| {
            eprintln!(
                "{}",
                diagnostics::format_diagnostic("Erro sintático", &source, e.span, &e.message)
            );
            std::process::exit(1);
        });

    // 3. Análise semântica (símbolos + tipos + regras/ciclos em `let`)
    let ctx = semantic::analyze(&program).unwrap_or_else(|errs| {
        for e in errs {
            eprintln!(
                "{}",
                diagnostics::format_diagnostic("Erro semântico", &source, e.span, &e.message)
            );
        }
        std::process::exit(1);
    });

    // 4. Geração de JavaScript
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Uso: trix <arquivo.txr> [saida.mjs]");
        eprintln!("     trix run <arquivo.txr> [saida.mjs]");
        std::process::exit(1);
    }

    if args[1] == "run" {
        let Some(input_path) = args.get(2) else {
            eprintln!("Uso: trix run <arquivo.txr> [saida.mjs]");
            std::process::exit(1);
        };
        let output_path = args
            .get(3)
            .cloned()
            .unwrap_or_else(|| default_output_path(input_path));
        compile_file(input_path, &output_path);
        std::process::exit(run_js(&output_path));
    }

    let input_path = &args[1];
    let output_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| default_output_path(input_path));
    compile_file(input_path, &output_path);
    println!("Compilado com sucesso: {output_path}");
}
