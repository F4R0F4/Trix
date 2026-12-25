use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use trix::{codegen, loader, semantic};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_loader_test_{prefix}_{pid}_{id}"));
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

#[test]
fn loads_simple_transitive_and_deduplicated_diamond_imports() {
    let dir = TempDir::new("diamond");
    dir.write(
        "common.txr",
        r#"
struct Metric(
  text: label
  num: value
)

vars(
  num: sharedCounter
)

fn doubleNum(num: x) -> num (
  return x * 2
)
"#,
    );
    dir.write(
        "a.txr",
        r#"
import './common.txr'

fn quadNum(num: x) -> num (
  return doubleNum(doubleNum(x))
)
"#,
    );
    dir.write(
        "sub/b.txr",
        r#"
import '../common.txr'

fn makeMetric(text: name, num: n) -> Metric (
  return Metric(label = name, value = doubleNum(n))
)
"#,
    );
    let entry = dir.write(
        "main.txr",
        r#"
import './a.txr'
import './sub/b.txr'

main(
  vars(
    Metric: m
  )
  attribute:sharedCounter = quadNum(3)
  attribute:m = makeMetric('score', sharedCounter)
  console:printLine(m.label '=' m.value)
)

load:main()
"#,
    );

    let (program, source_map) =
        loader::load_program(entry.to_str().unwrap()).expect("diamante deve carregar sem duplicatas");
    assert_eq!(source_map.files.len(), 4);

    let ctx = semantic::analyze(&program).expect("semantica deve passar no grafo em diamante");
    let js = codegen::javascript::generate(&program, &ctx);
    assert!(js.contains("function _default_Metric()"));
    assert!(js.contains("function _fn_doubleNum("));
    assert!(js.contains("function _fn_quadNum("));
    assert!(js.contains("function _fn_makeMetric("));
    assert!(js.contains("async function _block_main()"));
}

#[test]
fn rejects_direct_and_indirect_import_cycles() {
    // Ciclo direto: a -> a
    let direct_dir = TempDir::new("direct_cycle");
    let a_direct = direct_dir.write(
        "a.txr",
        r#"
import './a.txr'

main(
  console:printLine('never')
)
"#,
    );
    let err = loader::load_program(a_direct.to_str().unwrap())
        .expect_err("ciclo direto deve gerar erro");
    assert!(
        err.message.contains("Ciclo de importação detectado"),
        "esperado erro de ciclo direto, obtido: {}",
        err.message
    );
    assert!(
        err.message.contains("a.txr -> a.txr"),
        "esperada cadeia a.txr -> a.txr, obtido: {}",
        err.message
    );

    // Ciclo indireto: a -> b -> a
    let indirect_dir = TempDir::new("indirect_cycle");
    indirect_dir.write(
        "b.txr",
        r#"
import './a.txr'

fn fromB() -> num (
  return 2
)
"#,
    );
    let a_indirect = indirect_dir.write(
        "a.txr",
        r#"
import './b.txr'

fn fromA() -> num (
  return 1
)
"#,
    );
    let err = loader::load_program(a_indirect.to_str().unwrap())
        .expect_err("ciclo indireto deve gerar erro");
    assert!(
        err.message.contains("Ciclo de importação detectado"),
        "esperado erro de ciclo indireto, obtido: {}",
        err.message
    );
    assert!(
        err.message.contains("a.txr -> b.txr -> a.txr"),
        "esperada cadeia a.txr -> b.txr -> a.txr, obtido: {}",
        err.message
    );
}

#[test]
fn rejects_missing_imported_file() {
    let dir = TempDir::new("missing");
    let entry = dir.write(
        "main.txr",
        r#"
import './does_not_exist.txr'

main(
  console:printLine('hi')
)
"#,
    );
    let err = loader::load_program(entry.to_str().unwrap())
        .expect_err("arquivo inexistente deve gerar erro");
    assert!(
        err.message.contains("does_not_exist.txr"),
        "mensagem deve citar arquivo inexistente, obtido: {}",
        err.message
    );
    assert!(
        err.message.contains("main.txr:2:1"),
        "mensagem deve apontar localizacao no arquivo de entrada, obtido: {}",
        err.message
    );
}

#[test]
fn rejects_top_level_statements_in_imported_file() {
    // Caso 1: load:foo() em arquivo importado
    let dir1 = TempDir::new("top_stmt_load");
    dir1.write(
        "helper.txr",
        r#"
foo(
  console:printLine('foo')
)

load:foo()
"#,
    );
    let entry1 = dir1.write(
        "main.txr",
        r#"
import './helper.txr'

main(
  load:foo()
)
load:main()
"#,
    );
    let err1 = loader::load_program(entry1.to_str().unwrap())
        .expect_err("load: no topo de arquivo importado deve ser proibido");
    assert!(
        err1.message.contains("Instruções de topo não são permitidas em arquivo importado"),
        "mensagem inesperada: {}",
        err1.message
    );
    assert!(
        err1.message.contains("helper.txr:6:1"),
        "esperada localizacao em helper.txr:6:1, obtido: {}",
        err1.message
    );

    // Caso 2: console:printLine(...) em arquivo importado
    let dir2 = TempDir::new("top_stmt_call");
    dir2.write(
        "side_effect.txr",
        r#"
console:printLine('efeito colateral')
"#,
    );
    let entry2 = dir2.write(
        "main.txr",
        r#"
import './side_effect.txr'

main(
  console:printLine('ok')
)
"#,
    );
    let err2 = loader::load_program(entry2.to_str().unwrap())
        .expect_err("console:printLine no topo de arquivo importado deve ser proibido");
    assert!(
        err2.message.contains("Instruções de topo não são permitidas em arquivo importado"),
        "mensagem inesperada: {}",
        err2.message
    );
    assert!(
        err2.message.contains("side_effect.txr:2:1"),
        "esperada localizacao em side_effect.txr:2:1, obtido: {}",
        err2.message
    );
}

#[test]
fn formats_symbol_collision_diagnostic_with_correct_file_and_line_col() {
    let dir = TempDir::new("collision");
    dir.write(
        "lib.txr",
        r#"
fn calc(num: x) -> num (
  return x + 1
)
"#,
    );
    let entry = dir.write(
        "main.txr",
        r#"import './lib.txr'

fn calc(num: x) -> num (
  return x + 2
)

main(
  console:printLine(calc(1))
)
load:main()
"#,
    );

    let (program, source_map) =
        loader::load_program(entry.to_str().unwrap()).expect("loader deve carregar ambos os arquivos");
    let errs = semantic::analyze(&program).expect_err("colisao de fn deve gerar erro semantico");
    assert!(!errs.is_empty());

    let formatted = source_map.format_diagnostic("Erro semântico", errs[0].span, &errs[0].message);
    assert!(
        formatted.contains("main.txr:3:1"),
        "diagnostico deve apontar para main.txr:3:1, obtido:\n{}",
        formatted
    );
    assert!(
        formatted.contains("fn calc(num: x) -> num ("),
        "diagnostico deve incluir a linha fonte correta, obtido:\n{}",
        formatted
    );
    // Verifica também que o caminho completo do diretório temporário está presente
    assert!(
        formatted.contains(dir.path().file_name().unwrap().to_str().unwrap()),
        "diagnostico deve conter o caminho do arquivo, obtido:\n{}",
        formatted
    );
}

#[test]
fn json_parse_in_two_files_does_not_collide_spans() {
    let dir = TempDir::new("json_parse_spans");
    // Os dois arquivos têm `json:parse(...)` em posições locais muito próximas/idênticas;
    // com `base_offset` no SourceMap, cada Span é único em `ctx.json_parse_types`.
    dir.write(
        "parser_a.txr",
        r#"struct Alpha(
  text: name
)
fn parseAlpha(text: raw) -> Alpha (
  return json:parse(raw)
)
"#,
    );
    let entry = dir.write(
        "main.txr",
        r#"import './parser_a.txr'
struct Beta(
  num: count
)
fn parseBeta(text: raw) -> Beta (
  return json:parse(raw)
)
main(
  vars(
    Alpha: a
    Beta: b
  )
  attribute:a = parseAlpha('{"name":"ok"}')
  attribute:b = parseBeta('{"count":7}')
  console:printLine(a.name '=' b.count)
)
load:main()
"#,
    );

    let (program, _source_map) =
        loader::load_program(entry.to_str().unwrap()).expect("loader ok");
    let ctx = semantic::analyze(&program).expect("semantica ok para dois json:parse");
    assert_eq!(
        ctx.json_parse_types.len(),
        2,
        "ambos os json:parse devem ser registrados com spans distintos"
    );

    let js = codegen::javascript::generate(&program, &ctx);
    assert!(
        js.contains(r#"kind: "struct", name: "Alpha", fields: { name: { kind: "text" } }"#),
        "schema de Alpha ausente no JS:\n{}",
        js
    );
    assert!(
        js.contains(r#"kind: "struct", name: "Beta", fields: { count: { kind: "num" } }"#),
        "schema de Beta ausente no JS:\n{}",
        js
    );
}
