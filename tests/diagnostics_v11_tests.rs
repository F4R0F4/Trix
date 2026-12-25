use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::{loader, parser, semantic};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_v11_diag_{prefix}_{pid}_{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("criar diretorio temporario");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("criar subdiretorio temporario");
        }
        fs::write(&full, content).expect("escrever arquivo temporario");
        full
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn parse_src(src: &str) -> Result<parser::ast::Program, parser::parser::ParseError> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    Parser::new(tokens).parse_program()
}

fn analyze_src(src: &str) -> Result<semantic::SemanticContext, Vec<semantic::symbols::SemanticError>> {
    let program = parse_src(src).expect("parser ok");
    semantic::analyze(&program)
}

fn assert_valid_json_with_node(raw: &str) {
    let out = Command::new("node")
        .args(["-e", "const data = JSON.parse(process.argv[1]); if (typeof data.ok !== 'boolean' || !Array.isArray(data.diagnostics)) process.exit(2);", raw])
        .output()
        .expect("executar node para validar JSON");
    assert!(
        out.status.success(),
        "JSON inválido: {}\nstderr: {}",
        raw,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn lexer_emits_e001_e002_e003_with_hints() {
    for (src, expected_hint_part) in [
        ("main { }", "("),
        ("main(\n  console:printLine('a')\n}", ")"),
        ("main(\n  attribute:x = 1;\n)", "|"),
    ] {
        let err = Lexer::new(src).tokenize().expect_err("deve falhar no lexer com E001");
        assert_eq!(err.code, "E001", "esperado E001 para {src:?}");
        let hint = err.hint.as_deref().expect("E001 para delimitador deve ter hint");
        assert!(
            hint.contains(expected_hint_part),
            "hint de E001 deve mencionar '{expected_hint_part}', obtido: {hint}"
        );
    }

    let err_dq = Lexer::new("main(\n  console:printLine(\"oi\")\n)")
        .tokenize()
        .expect_err("aspas duplas devem falhar com E002");
    assert_eq!(err_dq.code, "E002");
    assert!(
        err_dq.hint.as_deref().unwrap_or("").contains("'"),
        "E002 deve sugerir aspas simples"
    );

    let err_unclosed = Lexer::new("main(\n  console:printLine('sem fechar\n)")
        .tokenize()
        .expect_err("string não fechada deve falhar com E003");
    assert_eq!(err_unclosed.code, "E003");
    assert!(err_unclosed.hint.is_some(), "E003 deve incluir hint");
}

#[test]
fn parser_emits_e010_and_e011_with_hints() {
    let err_assign = parse_src("vars(\n  num: x\n)\nmain(\n  x = 5\n)\n")
        .expect_err("x = 5 sem attribute: deve gerar E010");
    assert_eq!(err_assign.code, "E010");
    assert!(
        err_assign.hint.as_deref().unwrap_or("").contains("attribute:"),
        "E010 deve sugerir attribute:, obtido: {:?}",
        err_assign.hint
    );

    let err_struct = parse_src(
        "struct User(\n  text: name\n)\nvars(\n  User: u\n)\nmain(\n  attribute:u = User(name: 'Ana')\n)\n",
    )
    .expect_err("User(name: 'Ana') deve gerar E011");
    assert_eq!(err_struct.code, "E011");
    assert!(
        err_struct.hint.as_deref().unwrap_or("").contains("="),
        "E011 deve sugerir '=', obtido: {:?}",
        err_struct.hint
    );
}

#[test]
fn loader_emits_e020_e021_e022() {
    let dir = TempDir::new("loader_codes");

    // E020: arquivo inexistente
    let missing = dir.path().join("nao_existe.txr");
    let err_missing = loader::load_program(missing.to_str().unwrap()).expect_err("E020");
    assert_eq!(err_missing.diagnostics[0].code, "E020");

    // E021: ciclo de import
    dir.write("a.txr", "import './b.txr'\n");
    let b = dir.write("b.txr", "import './a.txr'\n");
    let err_cycle = loader::load_program(b.to_str().unwrap()).expect_err("E021");
    assert_eq!(err_cycle.diagnostics[0].code, "E021");

    // E022: statement de topo em módulo importado
    dir.write("mod_bad.txr", "console:printLine('nope')\n");
    let entry = dir.write(
        "entry.txr",
        "import './mod_bad.txr'\nmain(\n  console:printLine('ok')\n)\nload:main()\n",
    );
    let err_top = loader::load_program(entry.to_str().unwrap()).expect_err("E022");
    assert_eq!(err_top.diagnostics[0].code, "E022");
    assert!(err_top.diagnostics[0].hint.is_some());
}

#[test]
fn semantic_emits_e031_e033_e034_e035_with_surgical_hints() {
    // E031: '+' com text
    let errs_plus = analyze_src(
        "vars(\n  text: s\n)\nmain(\n  attribute:s = 'a' + 'b'\n)\n",
    )
    .expect_err("+ com text deve falhar com E031");
    assert!(errs_plus.iter().any(|e| {
        e.code == "E031"
            && e.hint
                .as_deref()
                .unwrap_or("")
                .contains("text:join")
    }));

    // E031: divergência num/text/bool sugerindo convert:*
    let errs_num_from_text = analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = '42'\n)\n")
        .expect_err("num = text deve gerar E031 com hint convert:toNum");
    assert!(errs_num_from_text.iter().any(|e| {
        e.code == "E031"
            && e.hint
                .as_deref()
                .unwrap_or("")
                .contains("convert:toNum")
    }));

    let errs_text_from_num = analyze_src("vars(\n  text: s\n)\nmain(\n  attribute:s = 42\n)\n")
        .expect_err("text = num deve gerar E031 com hint convert:toText");
    assert!(errs_text_from_num.iter().any(|e| {
        e.code == "E031"
            && e.hint
                .as_deref()
                .unwrap_or("")
                .contains("convert:toText")
    }));

    let errs_bool_from_text = analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = 'sim'\n)\n")
        .expect_err("bool = text deve gerar E031 com hint convert:toBool");
    assert!(errs_bool_from_text.iter().any(|e| {
        e.code == "E031"
            && e.hint
                .as_deref()
                .unwrap_or("")
                .contains("convert:toBool")
    }));

    // E033: vars(...) e let em if/while/for/try/catch
    for src in [
        "main(\n  if true then\n    vars(\n      num: x\n    )\n  end\n)\n",
        "main(\n  while (false) (\n    vars(\n      num: x\n    )\n  )\n)\n",
        "main(\n  for (i in 0..1) (\n    vars(\n      num: x\n    )\n  )\n)\n",
        "main(\n  try (\n    vars(\n      num: x\n    )\n  ) catch (err) (\n    console:printLine(err)\n  )\n)\n",
        "vars(\n  num: a, b\n)\nmain(\n  if true then\n    let (a + 1 = b)\n  end\n)\n",
    ] {
        let errs = analyze_src(src).expect_err("vars/let em escopo proibido deve gerar E033");
        assert!(
            errs.iter().any(|e| e.code == "E033" && e.hint.is_some()),
            "esperado E033 com hint para:\n{src}\nobtido: {errs:?}"
        );
    }

    // E034: global / I/O em fn ou let
    let errs_global_fn = analyze_src(
        "vars(\n  num: g\n)\nfn bad() -> num (\n  return g\n)\n",
    )
    .expect_err("global em fn deve gerar E034");
    assert!(errs_global_fn
        .iter()
        .any(|e| e.code == "E034" && e.hint.is_some()));

    let errs_io_let = analyze_src(
        "vars(\n  text: out\n)\nmain(\n  let (file:read('/tmp/x') = out)\n)\n",
    )
    .expect_err("I/O em let deve gerar E034");
    assert!(errs_io_let
        .iter()
        .any(|e| e.code == "E034" && e.hint.is_some()));

    // E035: ciclo em let e em struct
    let errs_let_cycle = analyze_src(
        "vars(\n  num: a, b\n)\nmain(\n  let (b + 1 = a)\n  let (a + 1 = b)\n)\n",
    )
    .expect_err("ciclo em let deve gerar E035");
    assert!(errs_let_cycle
        .iter()
        .any(|e| e.code == "E035" && e.hint.is_some()));

    let errs_struct_cycle = analyze_src(
        "struct Node(\n  Node: next\n)\nmain(\n  console:printLine('x')\n)\n",
    )
    .expect_err("ciclo em struct deve gerar E035");
    assert!(errs_struct_cycle
        .iter()
        .any(|e| e.code == "E035" && e.hint.is_some()));
}

#[test]
fn cli_check_json_covers_success_single_error_multifile_and_missing_file() {
    let dir = TempDir::new("cli_check_json");

    // 1. Sucesso
    let ok_file = dir.write(
        "ok.txr",
        "main(\n  console:printLine('ok')\n)\nload:main()\n",
    );
    let ok_out = Command::new(trix_bin())
        .args(["check", "--json"])
        .arg(&ok_file)
        .output()
        .expect("executar trix check --json");
    assert!(ok_out.status.success(), "exit 0 esperado");
    assert!(ok_out.stderr.is_empty(), "stderr deve ficar vazio em --json");
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert_valid_json_with_node(ok_stdout.trim());
    assert!(ok_stdout.contains("\"ok\":true"));
    assert!(ok_stdout.contains("\"diagnostics\":[]"));

    // 2. Erro simples com code, line, column, message, hint
    let bad_file = dir.write(
        "bad.txr",
        "vars(\n  num: x\n)\nmain(\n  attribute:x = 'texto'\n)\n",
    );
    let bad_out = Command::new(trix_bin())
        .args(["check", "--json"])
        .arg(&bad_file)
        .output()
        .expect("executar trix check --json em erro simples");
    assert_eq!(bad_out.status.code(), Some(1));
    assert!(bad_out.stderr.is_empty(), "stderr deve ficar vazio em --json");
    let bad_stdout = String::from_utf8_lossy(&bad_out.stdout);
    assert_valid_json_with_node(bad_stdout.trim());
    assert!(bad_stdout.contains("\"ok\":false"));
    assert!(bad_stdout.contains("\"code\":\"E031\""));
    assert!(bad_stdout.contains("\"line\":5"));
    assert!(bad_stdout.contains("\"column\":"));
    assert!(bad_stdout.contains("\"message\":"));
    assert!(bad_stdout.contains("convert:toNum"));

    // 3. Erro multi-arquivo em módulo importado (`file` aponta para o arquivo importado)
    let imported = dir.write(
        "helper.txr",
        "fn broken() -> num (\n  return 'errado'\n)\n",
    );
    let entry = dir.write(
        "main.txr",
        "import './helper.txr'\nmain(\n  console:printLine(broken())\n)\nload:main()\n",
    );
    let multi_out = Command::new(trix_bin())
        .args(["check", "--json"])
        .arg(&entry)
        .output()
        .expect("executar trix check --json multi-arquivo");
    assert_eq!(multi_out.status.code(), Some(1));
    assert!(multi_out.stderr.is_empty());
    let multi_stdout = String::from_utf8_lossy(&multi_out.stdout);
    assert_valid_json_with_node(multi_stdout.trim());
    let helper_name = imported.file_name().unwrap().to_str().unwrap();
    assert!(
        multi_stdout.contains(helper_name),
        "diagnóstico deve apontar para o módulo importado ({helper_name}), obtido: {multi_stdout}"
    );
    assert!(multi_stdout.contains("\"code\":\"E031\""));

    // 4. Arquivo inexistente (E020, ok: false, exit 1, APENAS JSON válido em stdout)
    let missing = dir.path().join("inexistente.txr");
    let miss_out = Command::new(trix_bin())
        .args(["check", "--json"])
        .arg(&missing)
        .output()
        .expect("executar trix check --json em arquivo inexistente");
    assert_eq!(miss_out.status.code(), Some(1));
    assert!(
        miss_out.stderr.is_empty(),
        "stderr deve estar vazio em E020 com --json, obteve: {}",
        String::from_utf8_lossy(&miss_out.stderr)
    );
    let miss_stdout = String::from_utf8_lossy(&miss_out.stdout);
    assert_valid_json_with_node(miss_stdout.trim());
    assert!(miss_stdout.contains("\"ok\":false"));
    assert!(miss_stdout.contains("\"code\":\"E020\""));
}
