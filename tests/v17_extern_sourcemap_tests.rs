use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::semantic::analyze_for_target;
use trix::Target;

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "trix_v17_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&full, content).expect("write temp file");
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

fn check_semantic(src: &str) -> Result<(), Vec<String>> {
    let mut lexer = Lexer::new(src);
    let tokens = lexer.tokenize().expect("lex");
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program().expect("parse");
    match analyze_for_target(&program, Target::Node) {
        Ok(_) => Ok(()),
        Err(errs) => Err(errs.into_iter().map(|e| format!("{}: {}", e.code, e.message)).collect()),
    }
}

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

#[test]
fn extern_typing_sync_async_void_and_errors() {
    // Valid sync, async, and void externs
    let ok_src = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
  fn notify(text: msg)
)

vars(
  num: n
  text: s
)

main(
  attribute:n = helper:clamp(10, 0, 5)
  attribute:s = helper:fetchLabel('abc')
  helper:notify('done')
)

load:main()
"#;
    assert!(check_semantic(ok_src).is_ok(), "valid extern should pass");

    // Void extern used in expression -> E031
    let void_in_expr = r#"
extern './helper.mjs' as helper (
  fn notify(text: msg)
)
vars(
  text: s
)
main(
  attribute:s = helper:notify('oops')
)
"#;
    let errs = check_semantic(void_in_expr).expect_err("void in expr must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E031:")),
        "expected E031 for void extern in expr, got: {errs:?}"
    );

    // Wrong argument type -> E031
    let wrong_arg_type = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)
vars(
  num: n
)
main(
  attribute:n = helper:clamp('bad', 0, 5)
)
"#;
    let errs = check_semantic(wrong_arg_type).expect_err("wrong arg type must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E031:")),
        "expected E031 for wrong arg type, got: {errs:?}"
    );

    // Interpolated string passed to extern -> E031
    let interpolated_arg = r#"
extern './helper.mjs' as helper (
  async fn fetchLabel(text: id) -> text
)
vars(
  text: s
)
main(
  attribute:s = helper:fetchLabel('id-' (1))
)
"#;
    let errs = check_semantic(interpolated_arg).expect_err("interpolated arg must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E031:")),
        "expected E031 for interpolated arg in extern, got: {errs:?}"
    );

    // Wrong arity -> E037
    let wrong_arity = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)
vars(
  num: n
)
main(
  attribute:n = helper:clamp(1, 2)
)
"#;
    let errs = check_semantic(wrong_arity).expect_err("wrong arity must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E037:")),
        "expected E037 for wrong arity, got: {errs:?}"
    );

    // Missing extern function -> E037
    let missing_fn = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)
main(
  helper:doesNotExist()
)
"#;
    let errs = check_semantic(missing_fn).expect_err("missing extern fn must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E037:")),
        "expected E037 for missing extern fn, got: {errs:?}"
    );
}

#[test]
fn extern_alias_collisions_and_duplicate_fn_e030() {
    // Alias collides with stdlib module
    let stdlib_collision = r#"
extern './fake.mjs' as math (
  fn foo() -> num
)
"#;
    let errs = check_semantic(stdlib_collision).expect_err("stdlib alias collision must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E030:")),
        "expected E030 for stdlib alias collision, got: {errs:?}"
    );

    // Alias collides with another extern
    let dup_alias = r#"
extern './a.mjs' as ext (
  fn a() -> num
)
extern './b.mjs' as ext (
  fn b() -> num
)
"#;
    let errs = check_semantic(dup_alias).expect_err("duplicate extern alias must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E030:")),
        "expected E030 for duplicate extern alias, got: {errs:?}"
    );

    // Duplicate function inside same extern block
    let dup_fn = r#"
extern './a.mjs' as ext (
  fn dup(num: x) -> num
  fn dup(num: y) -> num
)
"#;
    let errs = check_semantic(dup_fn).expect_err("duplicate fn in extern must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E030:")),
        "expected E030 for duplicate fn in extern, got: {errs:?}"
    );
}

#[test]
fn extern_purity_rejected_in_fn_and_let_e034() {
    let in_pure_fn = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)
fn bad(num: x) -> num (
  return helper:clamp(x, 0, 10)
)
"#;
    let errs = check_semantic(in_pure_fn).expect_err("extern in pure fn must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E034:")),
        "expected E034 for extern in pure fn, got: {errs:?}"
    );

    let in_let = r#"
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)
vars(
  num: x, y
)
main(
  attribute:x = 5
  let (helper:clamp(x, 0, 10) = y)
)
"#;
    let errs = check_semantic(in_let).expect_err("extern in let must fail");
    assert!(
        errs.iter().any(|e| e.starts_with("E034:")),
        "expected E034 for extern in let, got: {errs:?}"
    );
}

#[test]
fn extern_shared_across_imported_txr_files() {
    let dir = TempDir::new("extern_import");
    dir.write(
        "helper.mjs",
        "export function doubleVal(x) { return x * 2; }\nexport async function tag(s) { return `[${s}]`; }\n",
    );
    dir.write(
        "bindings.txr",
        "extern './helper.mjs' as helper (\n  fn doubleVal(num: x) -> num\n  async fn tag(text: s) -> text\n)\n",
    );
    let main_txr = dir.write(
        "main.txr",
        r#"import './bindings.txr'

vars(
  num: n
  text: t
)

main(
  attribute:n = helper:doubleVal(21)
  attribute:t = helper:tag('shared')
  console:printLine(n ' ' t)
)

load:main()
"#,
    );

    let out = Command::new(trix_bin())
        .args(["run", main_txr.to_str().unwrap()])
        .output()
        .expect("run trix");
    assert!(
        out.status.success(),
        "trix run failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "42 [shared]");
}

#[test]
fn formatter_check_on_extern_code() {
    let dir = TempDir::new("fmt_extern");
    let file = dir.write(
        "fmt_test.txr",
        "extern './helper.mjs' as helper (\n  fn clamp(num: val, num: min, num: max) -> num\n  async fn fetchLabel(text: id) -> text\n)\n\nmain(\n  console:printLine('ok')\n)\n",
    );

    let check = Command::new(trix_bin())
        .args(["fmt", "--check", file.to_str().unwrap()])
        .output()
        .expect("run trix fmt --check");
    assert!(
        check.status.success(),
        "expected fmt --check to pass, stderr={}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn sourcemap_v3_generated_and_no_sourcemap_flag() {
    let dir = TempDir::new("sourcemap");
    let txr = dir.write(
        "app.txr",
        "vars(\n  num: x\n)\nmain(\n  attribute:x = 42\n  console:printLine(x)\n)\nload:main()\n",
    );
    let out_js = dir.path().join("app.mjs");
    let out_map = dir.path().join("app.mjs.map");

    // 1. Default build generates valid Source Map v3 + sourceMappingURL
    let build = Command::new(trix_bin())
        .args(["build", txr.to_str().unwrap(), out_js.to_str().unwrap()])
        .output()
        .expect("trix build");
    assert!(
        build.status.success(),
        "trix build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let js_text = fs::read_to_string(&out_js).expect("read out.mjs");
    assert!(
        js_text.contains("//# sourceMappingURL=app.mjs.map"),
        "expected sourceMappingURL comment in generated JS"
    );
    assert!(out_map.exists(), "expected app.mjs.map to exist");

    let map_text = fs::read_to_string(&out_map).expect("read app.mjs.map");
    let validate_map = Command::new("node")
        .args([
            "-e",
            r#"
            const fs = require('node:fs');
            const m = JSON.parse(fs.readFileSync(process.argv[1], 'utf8'));
            if (m.version !== 3) throw new Error('expected version 3');
            if (m.file !== 'app.mjs') throw new Error('expected file app.mjs, got ' + m.file);
            if (!Array.isArray(m.sources) || m.sources.length === 0) throw new Error('empty sources');
            if (!Array.isArray(m.sourcesContent) || m.sourcesContent.length === 0) throw new Error('empty sourcesContent');
            if (typeof m.mappings !== 'string' || m.mappings.length === 0) throw new Error('empty mappings');
            "#,
            out_map.to_str().unwrap(),
        ])
        .output()
        .expect("validate source map JSON with node");
    assert!(
        validate_map.status.success(),
        "invalid source map JSON:\n{map_text}\nstderr={}",
        String::from_utf8_lossy(&validate_map.stderr)
    );

    // 2. Build with --no-sourcemap produces no .map and no sourceMappingURL
    let out_no_map_js = dir.path().join("nomap.mjs");
    let out_no_map = dir.path().join("nomap.mjs.map");
    let build_no_map = Command::new(trix_bin())
        .args([
            "build",
            txr.to_str().unwrap(),
            out_no_map_js.to_str().unwrap(),
            "--no-sourcemap",
        ])
        .output()
        .expect("trix build --no-sourcemap");
    assert!(
        build_no_map.status.success(),
        "trix build --no-sourcemap failed: {}",
        String::from_utf8_lossy(&build_no_map.stderr)
    );
    let js_no_map_text = fs::read_to_string(&out_no_map_js).expect("read nomap.mjs");
    assert!(
        !js_no_map_text.contains("sourceMappingURL"),
        "did not expect sourceMappingURL with --no-sourcemap"
    );
    assert!(
        !out_no_map.exists(),
        "did not expect .map file with --no-sourcemap"
    );
}

#[test]
fn real_node_enable_source_maps_stack_trace_points_to_txr_line() {
    let dir = TempDir::new("stacktrace");
    // Line 1: main(
    // Line 2:   console:printLine('before boom')
    // Line 3:   throw 'boom-v17'
    // Line 4: )
    // Line 5: load:main()
    let txr = dir.write(
        "crash.txr",
        "main(\n  console:printLine('before boom')\n  throw 'boom-v17'\n)\nload:main()\n",
    );
    let out_js = dir.path().join("crash.mjs");

    let build = Command::new(trix_bin())
        .args(["build", txr.to_str().unwrap(), out_js.to_str().unwrap()])
        .output()
        .expect("trix build");
    assert!(
        build.status.success(),
        "trix build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let node_out = Command::new("node")
        .args(["--enable-source-maps", out_js.to_str().unwrap()])
        .output()
        .expect("run node --enable-source-maps");
    assert!(
        !node_out.status.success(),
        "expected uncaught throw to exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&node_out.stderr);
    assert!(
        stderr.contains("boom-v17"),
        "expected error message in stderr, got:\n{stderr}"
    );
    assert!(
        stderr.contains("crash.txr:3"),
        "expected stack trace to point to crash.txr:3, got:\n{stderr}"
    );
}

#[test]
fn interop_demo_example_runs_successfully() {
    let dir = TempDir::new("interop_demo_run");
    let out_js = dir.path().join("interop_out.mjs");

    // Copy helper.mjs next to out_js? Actually relative specifier './helper.mjs' resolves relative to out_js!
    // So let's compile into examples/interop_demo? Better: copy examples/interop_demo into temp dir so we never dirty the repo!
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let helper_src = fs::read_to_string(repo_root.join("examples/interop_demo/helper.mjs"))
        .expect("read examples/interop_demo/helper.mjs");
    let app_src = fs::read_to_string(repo_root.join("examples/interop_demo/app.txr"))
        .expect("read examples/interop_demo/app.txr");

    dir.write("helper.mjs", &helper_src);
    let app_path = dir.write("app.txr", &app_src);

    let run = Command::new(trix_bin())
        .args(["run", app_path.to_str().unwrap(), out_js.to_str().unwrap()])
        .output()
        .expect("run interop_demo");
    assert!(
        run.status.success(),
        "interop_demo failed: stdout={} stderr={}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("clamped=100") && stdout.contains("label=[item:TRIX-17]"),
        "unexpected interop_demo output:\n{stdout}"
    );
}
