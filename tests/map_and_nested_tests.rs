use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use trix::formatter::format_source;
use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::{codegen, semantic};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

fn parse_src(src: &str) -> Result<trix::parser::ast::Program, trix::parser::parser::ParseError> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    Parser::new(tokens).parse_program()
}

fn analyze_src(
    src: &str,
) -> Result<semantic::SemanticContext, Vec<semantic::symbols::SemanticError>> {
    let program = parse_src(src).expect("parser ok");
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
        let path = std::env::temp_dir().join(format!("trix_v12_test_{pid}_{id}_{name}"));
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn run_node(js: &str, name: &str) -> String {
    let mjs = TempFile::new(name);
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn map_keys_diagnostics_empty_context_colon_and_braces() {
    // Chaves primitivas válidas: text, num, char, bool
    let valid = r#"
vars(
  map<text, num>: mText
  map<num, text>: mNum
  map<char, bool>: mChar
  map<bool, num>: mBool
  char: kChar
)

main(
  attribute:mText = map('a' = 1, 'b' = 2)
  attribute:mNum = map(1 = 'um', 2 = 'dois')
  attribute:mChar = map(kChar = true)
  attribute:mBool = map(true = 10, false = 20)
  attribute:mText = map()
)
"#;
    analyze_src(valid).expect("map com chaves primitivas text/num/char/bool deve ser válido");

    // Erro E031 + hint para chave não primitiva: list, struct, map
    for bad_src in [
        "vars(\n  map<list<num>, text>: bad\n)\nmain(\n  console:printLine('x')\n)\n",
        "struct K(\n  num: id\n)\nvars(\n  map<K, text>: bad\n)\nmain(\n  console:printLine('x')\n)\n",
        "vars(\n  map<map<text, num>, text>: bad\n)\nmain(\n  console:printLine('x')\n)\n",
    ] {
        let errs = analyze_src(bad_src).expect_err("chave não primitiva em map deve falhar");
        assert!(
            errs.iter()
                .any(|e| e.code == "E031" && e.hint.as_deref().unwrap_or("").contains("primitivo")),
            "esperado E031 com hint de tipo primitivo, obtido: {errs:?}"
        );
    }

    // map() vazio sem contexto -> E038 + hint
    let err_empty = analyze_src("main(\n  console:printLine(map:len(map()))\n)\n")
        .expect_err("map() vazio sem contexto deve falhar com E038");
    assert!(
        err_empty
            .iter()
            .any(|e| e.code == "E038" && e.hint.is_some()),
        "esperado E038 com hint para map() sem contexto, obtido: {err_empty:?}"
    );

    // map(k: v) -> E011 + hint
    let err_colon = parse_src(
        "vars(\n  map<text, num>: m\n)\nmain(\n  attribute:m = map('a': 1)\n)\n",
    )
    .expect_err("map('a': 1) deve falhar com E011");
    assert_eq!(err_colon.code, "E011");
    assert!(
        err_colon.hint.as_deref().unwrap_or("").contains("="),
        "E011 em map literal deve sugerir '=', obtido: {:?}",
        err_colon.hint
    );

    // {} -> E001 com hint mencionando map(...)
    let err_brace = Lexer::new("vars(\n  map<text, num>: m\n)\nmain(\n  attribute:m = {}\n)\n")
        .tokenize()
        .expect_err("{} deve falhar no lexer com E001");
    assert_eq!(err_brace.code, "E001");
    assert!(
        err_brace
            .hint
            .as_deref()
            .unwrap_or("")
            .contains("map("),
        "hint de E001 para '{{' deve mencionar map(...), obtido: {:?}",
        err_brace.hint
    );
}

#[test]
fn nested_collections_and_struct_cycles_through_map_and_nested_list() {
    let valid = r#"
vars(
  list<list<num>>: matrix
  list<map<text, num>>: rows
  map<text, list<num>>: groups
)

main(
  attribute:matrix = [[1, 2], [3, 4]]
  attribute:rows = [map('a' = 1), map('b' = 2)]
  attribute:groups = map('even' = [2, 4], 'empty' = [])
)
"#;
    analyze_src(valid).expect("coleções aninhadas válidas devem passar na semântica");

    // Ciclo struct passando por map<text, Node>
    let err_map_cycle = analyze_src(
        "struct Node(\n  map<text, Node>: children\n)\nmain(\n  console:printLine('x')\n)\n",
    )
    .expect_err("ciclo struct via map<text, Node> deve falhar com E035");
    assert!(
        err_map_cycle.iter().any(|e| e.code == "E035"),
        "esperado E035 para ciclo via map, obtido: {err_map_cycle:?}"
    );

    // Ciclo struct passando por list<list<Node>>
    let err_list_cycle = analyze_src(
        "struct Node(\n  list<list<Node>>: grid\n)\nmain(\n  console:printLine('x')\n)\n",
    )
    .expect_err("ciclo struct via list<list<Node>> deve falhar com E035");
    assert!(
        err_list_cycle.iter().any(|e| e.code == "E035"),
        "esperado E035 para ciclo via list<list<Node>>, obtido: {err_list_cycle:?}"
    );
}

#[test]
fn chained_indexing_and_mutation_in_node_runtime() {
    let src = r#"
struct Invoice(
  bool: paid
  list<text>: tags
)

vars(
  list<list<num>>: matrix
  map<text, Invoice>: byId
  text: id
  num: cell
)

main(
  attribute:matrix = [[10, 20], [30, 40]]
  attribute:cell = matrix[1][0]
  attribute:matrix[1][0] = 99

  attribute:id = 'inv-1'
  attribute:byId = map('inv-1' = Invoice(paid = false, tags = ['open', 'q4']))
  attribute:byId[id].paid = true
  attribute:byId[id].tags[0] = 'x'

  console:printLine('before=' cell ',after=' (matrix[1][0]))
  console:printLine('paid=' (byId[id].paid) ',tag0=' (byId[id].tags[0]))
)

load:main()
"#;
    let js = compile(src);
    let stdout = run_node(&js, "chained_indexing.mjs");
    assert!(stdout.contains("before=30,after=99"), "stdout:\n{stdout}");
    assert!(stdout.contains("paid=true,tag0=x"), "stdout:\n{stdout}");
}

#[test]
fn map_stdlib_all_eight_actions_purity_and_runtime() {
    // 1. Rejeições semânticas de mutadores em let, parâmetros, globais em fn e interpolação
    let blocked_in_let = r#"
vars(
  map<text, num>: scores
  bool: removed
)
main(
  let (map:remove(scores, 'a') = removed)
)
"#;
    assert!(
        analyze_src(blocked_in_let).is_err(),
        "mutador map:remove deve ser bloqueado em let"
    );

    let blocked_param_mut = r#"
fn mutateParam(map<text, num>: m) -> num (
  map:set(m, 'x', 1)
  return map:len(m)
)
"#;
    assert!(
        analyze_src(blocked_param_mut).is_err(),
        "mutador map:set em parâmetro de fn deve ser bloqueado"
    );

    let blocked_global_in_fn = r#"
vars(
  map<text, num>: g
)
fn mutateGlobal() -> num (
  map:clear(g)
  return 0
)
"#;
    assert!(
        analyze_src(blocked_global_in_fn).is_err(),
        "mutador map:clear em global dentro de fn deve ser bloqueado"
    );

    let blocked_interp = r#"
vars(
  map<text, num>: m
)
main(
  map:set(m, 'a' 'b', 1)
)
"#;
    assert!(
        analyze_src(blocked_interp).is_err(),
        "argumento interpolado em map: deve ser rejeitado"
    );

    // 2. Execução completa no Node.js das 8 ações em bloco, fn pura e let
    let src = r#"
fn inspectAndMutateLocal(map<text, num>: input) -> num (
  vars(
    map<text, num>: localMap
    bool: wasRemoved
  )
  map:set(localMap, 'base', map:getOr(input, 'a', 0))
  map:set(localMap, 'extra', 5)
  attribute:wasRemoved = map:remove(localMap, 'extra')
  if wasRemoved and map:has(localMap, 'base') then
    return map:len(localMap) + localMap['base']
  end
  return 0
)

vars(
  map<text, num>: scores
  num: totalEntries, fallbackVal, fromFn
  bool: hadB, hadMissing
  list<text>: ks
  list<num>: vs
)

main(
  let (map:len(scores) = totalEntries)
  let (map:getOr(scores, 'missing', 77) = fallbackVal)

  attribute:scores = map('a' = 10, 'b' = 20)
  map:set(scores, 'c', 30)
  attribute:ks = map:keys(scores)
  attribute:vs = map:values(scores)
  attribute:fromFn = inspectAndMutateLocal(scores)

  console:printLine('len=' totalEntries ',hasA=' (map:has(scores, 'a')) ',fallback=' fallbackVal)
  console:printLine('keys=' (text:join(ks, ',')) ',v2=' (vs[2]) ',fn=' fromFn)

  attribute:hadB = map:remove(scores, 'b')
  attribute:hadMissing = map:remove(scores, 'zzz')
  map:remove(scores, 'a')
  console:printLine('removed=' hadB ',' hadMissing ',afterRemoveLen=' totalEntries)

  map:clear(scores)
  console:printLine('afterClearLen=' totalEntries)
)

load:main()
"#;
    let js = compile(src);
    let stdout = run_node(&js, "map_all_actions.mjs");
    assert!(
        stdout.contains("len=3,hasA=true,fallback=77"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("keys=a,b,c,v2=30,fn=11"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("removed=true,false,afterRemoveLen=1"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("afterClearLen=0"), "stdout:\n{stdout}");
}

#[test]
fn map_missing_key_throws_range_error_and_get_or_fallback_works() {
    let src = r#"
vars(
  map<text, num>: prices
  num: val, safeVal
  text: caught
)

main(
  attribute:prices = map('coffee' = 12)
  attribute:safeVal = map:getOr(prices, 'tea', 5)
  try (
    attribute:val = prices['tea']
  ) catch (err) (
    attribute:caught = err
  )
  console:printLine('safe=' safeVal ',caught=' (text:contains(caught, 'tea')))
)

load:main()
"#;
    let js = compile(src);
    assert!(js.contains("RangeError"), "runtime deve lançar RangeError");
    let stdout = run_node(&js, "map_range_error.mjs");
    assert!(stdout.contains("safe=5,caught=true"), "stdout:\n{stdout}");
}

#[test]
fn json_stringify_and_parse_support_nested_lists_and_text_maps_and_reject_non_text_key() {
    // Erro semântico E031 + hint para map<num, text> em json:stringify e json:parse
    let bad_stringify = r#"
vars(
  map<num, text>: byCode
  text: raw
)
main(
  attribute:raw = json:stringify(byCode)
)
"#;
    let errs_str = analyze_src(bad_stringify).expect_err("json:stringify(map<num, text>) deve falhar");
    assert!(
        errs_str
            .iter()
            .any(|e| e.code == "E031" && e.hint.as_deref().unwrap_or("").contains("text")),
        "esperado E031 com hint mencionando text, obtido: {errs_str:?}"
    );

    let bad_parse = r#"
vars(
  map<num, text>: byCode
)
main(
  attribute:byCode = json:parse('{"1":"um"}')
)
"#;
    let errs_parse = analyze_src(bad_parse).expect_err("json:parse para map<num, text> deve falhar");
    assert!(
        errs_parse
            .iter()
            .any(|e| e.code == "E031" && e.hint.as_deref().unwrap_or("").contains("text")),
        "esperado E031 com hint mencionando text, obtido: {errs_parse:?}"
    );

    // Roundtrip real no Node.js: list<list<num>>, map<text, num>, list<map<text, num>>, struct com map<text, list<text>>
    let src = r#"
struct Catalog(
  text: name
  map<text, list<text>>: groups
)

vars(
  list<list<num>>: m1, m2
  map<text, num>: map1, map2
  list<map<text, num>>: lm1, lm2
  Catalog: cat1, cat2
  text: j1, j2, j3, j4
)

main(
  attribute:m1 = [[1, 2], [3, 4]]
  attribute:j1 = json:stringify(m1)
  attribute:m2 = json:parse(j1)

  attribute:map1 = map('x' = 10, 'y' = 20)
  attribute:j2 = json:stringify(map1)
  attribute:map2 = json:parse(j2)

  attribute:lm1 = [map('a' = 1), map('b' = 2)]
  attribute:j3 = json:stringify(lm1)
  attribute:lm2 = json:parse(j3)

  attribute:cat1 = Catalog(name = 'store', groups = map('fruit' = ['apple', 'pear']))
  attribute:j4 = json:stringify(cat1)
  attribute:cat2 = json:parse(j4)

  console:printLine('m2=' (m2[1][1]) ',map2=' (map2['y']) ',lm2=' (lm2[1]['b']) ',cat2=' (cat2.name) ':' (cat2.groups['fruit'][1]))
)

load:main()
"#;
    let js = compile(src);
    let stdout = run_node(&js, "json_map_nested.mjs");
    assert!(
        stdout.contains("m2=4,map2=20,lm2=2,cat2=store:pear"),
        "stdout:\n{stdout}"
    );
}

#[test]
fn formatter_idempotency_and_cli_check_json_for_map_key_error() {
    let messy = "\
vars(
map<text, list<num>>: groups
list<list<num>>: matrix
)
main(
attribute:groups = map('a' = [1, 2], 'b' = [3, 4])
attribute:matrix = [[1, 2], [3, 4]]
map:set(groups, 'c', [5])
)
";
    let first = format_source(messy).expect("primeira formatação deve passar");
    let second = format_source(&first).expect("segunda formatação deve passar");
    assert_eq!(first, second, "trix fmt deve ser idempotente para map e list<list<T>>");
    assert!(first.contains("  map<text, list<num>>: groups\n"));
    assert!(first.contains("  list<list<num>>: matrix\n"));

    let bad_file = TempFile::new("bad_map_key.txr");
    fs::write(
        &bad_file.path,
        "vars(\n  map<list<num>, text>: invalid\n)\nmain(\n  console:printLine('x')\n)\n",
    )
    .expect("gravar arquivo temporario");

    let out = Command::new(trix_bin())
        .args(["check", "--json"])
        .arg(&bad_file.path)
        .output()
        .expect("executar trix check --json");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty(), "stderr deve ficar vazio em --json");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"ok\":false"), "stdout: {stdout}");
    assert!(stdout.contains("\"code\":\"E031\""), "stdout: {stdout}");
    assert!(stdout.contains("primitivo"), "stdout: {stdout}");
}
