use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::{codegen, semantic};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn analyze_src(src: &str) -> Result<semantic::SemanticContext, Vec<semantic::symbols::SemanticError>> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    semantic::analyze(&program)
}

fn compile(src: &str) -> String {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    let ctx = semantic::analyze(&program).expect("semantica ok");
    codegen::javascript::generate(&program, &ctx)
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(name: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_convert_test_{pid}_{id}_{name}"));
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn accepts_valid_convert_calls_in_block_pure_fn_and_let() {
    let src = r#"
fn describe(num: n, bool: b, char: c, text: t) -> text (
  vars(
    num: parsed
    bool: flag
  )
  attribute:parsed = convert:toNum(t) + convert:toNum(b)
  attribute:flag = convert:toBool(n) and convert:toBool('sim')
  return text:join([
    convert:toText(parsed),
    convert:toText(flag),
    convert:toText(c),
    convert:toText(t)
  ], '|')
)

vars(
  num: baseNum
  text: numAsText, rawNum
  bool: flagFromNum
)

main(
  let (convert:toText(baseNum) = numAsText)
  let (convert:toBool(baseNum) = flagFromNum)
  attribute:baseNum = convert:toNum(' 3,14 ')
  attribute:rawNum = describe(baseNum, true, console:readChar(''), ' 10 ')
  console:printLine(numAsText ' ' flagFromNum ' ' rawNum)
)

load:main()
"#;
    let ctx = analyze_src(src).expect("chamadas válidas de convert: devem passar na semântica");
    assert!(ctx.let_deps["numAsText"].contains("baseNum"));
    assert!(ctx.let_deps["flagFromNum"].contains("baseNum"));
}

#[test]
fn rejects_invalid_convert_types_arity_and_interpolated_args() {
    // Tipo inválido em toText (list<num>)
    let errs = analyze_src(
        "vars(\n  text: s\n)\nmain(\n  attribute:s = convert:toText([1, 2])\n)\n",
    )
    .expect_err("toText(list) deve falhar");
    assert!(errs.iter().any(|e| e.code == "E031"));

    // Tipo inválido em toNum (num)
    let errs = analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = convert:toNum(42)\n)\n")
        .expect_err("toNum(num) deve falhar");
    assert!(errs.iter().any(|e| e.code == "E031"));

    // Tipo inválido em toBool (bool)
    let errs = analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = convert:toBool(true)\n)\n")
        .expect_err("toBool(bool) deve falhar");
    assert!(errs.iter().any(|e| e.code == "E031"));

    // Aridade inválida
    let errs = analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = convert:toNum('1', '2')\n)\n")
        .expect_err("toNum com 2 args deve falhar");
    assert!(errs.iter().any(|e| e.code == "E037"));

    // Ação desconhecida
    let errs = analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = convert:toFloat('1')\n)\n")
        .expect_err("convert:toFloat deve falhar");
    assert!(errs.iter().any(|e| e.code == "E037"));

    // CallArg::Interpolated rejeitado
    let errs = analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = convert:toNum('1' '2')\n)\n")
        .expect_err("argumento interpolado em convert: deve falhar");
    assert!(errs.iter().any(|e| e.code == "E031" || e.code == "E037"));
}

#[test]
fn generates_and_executes_convert_stdlib_in_node() {
    let src = r#"
fn calcRatio(text: a, bool: b) -> text (
  return convert:toText(convert:toNum(a) + convert:toNum(b))
)

vars(
  num: pi, fromTrue, fromFalse, tmpNum
  bool: bSim, bNao, bZero, bTwo, tmpBool
  text: tNum, tBool, tSum, eEmpty, eAbc, eTalvez
)

main(
  attribute:pi = convert:toNum(' 3,14 ')
  attribute:fromTrue = convert:toNum(true)
  attribute:fromFalse = convert:toNum(false)
  attribute:bSim = convert:toBool('sim')
  attribute:bNao = convert:toBool('não')
  attribute:bZero = convert:toBool(0)
  attribute:bTwo = convert:toBool(2)
  attribute:tNum = convert:toText(42)
  attribute:tBool = convert:toText(false)
  attribute:tSum = calcRatio(' 3,14 ', true)

  try (
    attribute:tmpNum = convert:toNum('')
  ) catch (err) (
    attribute:eEmpty = err
  )

  try (
    attribute:tmpNum = convert:toNum('abc')
  ) catch (err) (
    attribute:eAbc = err
  )

  try (
    attribute:tmpBool = convert:toBool('talvez')
  ) catch (err) (
    attribute:eTalvez = err
  )

  console:printLine('pi=' pi)
  console:printLine('fromTrue=' fromTrue ',fromFalse=' fromFalse)
  console:printLine('bools=' bSim ',' bNao ',' bZero ',' bTwo)
  console:printLine('texts=' tNum ',' tBool ',' tSum)
  console:printLine('eEmpty=' (text:len(eEmpty) > 0))
  console:printLine('eAbc=' (text:len(eAbc) > 0))
  console:printLine('eTalvez=' (text:len(eTalvez) > 0))
)

load:main()
"#;
    let js = compile(src);
    assert!(js.contains("const _convert = {"));
    assert!(js.contains("_convert.toNum(\" 3,14 \")"));
    assert!(js.contains("_convert.toBool(\"sim\")"));
    assert!(js.contains("_convert.toText(42)"));
    assert!(!js.contains("await _convert."));

    let mjs = TempFile::new("convert_runtime.mjs");
    fs::write(&mjs.path, js).expect("gravar .mjs temporario");

    let out = Command::new("node")
        .arg(&mjs.path)
        .output()
        .expect("executar bundle .mjs no Node.js");
    assert!(
        out.status.success(),
        "execução no Node.js falhou, stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let expected_lines = [
        "pi=3.14",
        "fromTrue=1,fromFalse=0",
        "bools=true,false,false,true",
        "texts=42,false,4.140000000000001",
        "eEmpty=true",
        "eAbc=true",
        "eTalvez=true",
    ];
    for expected in expected_lines {
        assert!(
            stdout.contains(expected),
            "stdout não contém '{expected}', obtido:\n{stdout}"
        );
    }
}
