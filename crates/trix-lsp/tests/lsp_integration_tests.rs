use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use lsp_types::Url;
use serde_json::{json, Value};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "trix_lsp_int_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) -> (PathBuf, Url) {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&full, content).expect("write test file");
        let canon = fs::canonicalize(&full).unwrap_or(full);
        let uri = Url::from_file_path(&canon).expect("file path to url");
        (canon, uri)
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

struct LspHarness {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl LspHarness {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_trix-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn trix-lsp");
        let stdin = child.stdin.take().expect("take stdin");
        let stdout = BufReader::new(child.stdout.take().expect("take stdout"));
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    fn send_raw(&mut self, msg: &Value) {
        let body = serde_json::to_string(msg).expect("serialize json-rpc");
        write!(
            self.stdin,
            "Content-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .expect("write lsp message");
        self.stdin.flush().expect("flush lsp stdin");
    }

    fn read_message(&mut self) -> Value {
        let mut content_length: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .expect("read lsp header line");
            assert!(n > 0, "unexpected EOF reading LSP headers");
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed
                .strip_prefix("Content-Length:")
                .or_else(|| trimmed.strip_prefix("content-length:"))
            {
                content_length = Some(rest.trim().parse::<usize>().expect("parse Content-Length"));
            }
        }
        let len = content_length.expect("missing Content-Length header");
        let mut buf = vec![0u8; len];
        self.stdout
            .read_exact(&mut buf)
            .expect("read lsp message body");
        serde_json::from_slice(&buf).expect("parse json-rpc body")
    }

    fn send_request(&mut self, method: &str, params: Value) -> (Value, Vec<Value>) {
        let id = self.next_id;
        self.next_id += 1;
        self.send_raw(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));

        let mut notifications = Vec::new();
        loop {
            let msg = self.read_message();
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                return (msg, notifications);
            }
            notifications.push(msg);
        }
    }

    fn send_notification(&mut self, method: &str, params: Value) {
        self.send_raw(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    fn initialize(&mut self, root_dir: &Path) -> Value {
        let root_uri = Url::from_directory_path(root_dir)
            .map(|u| Value::String(u.to_string()))
            .unwrap_or(Value::Null);
        let (resp, _) = self.send_request(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "capabilities": {}
            }),
        );
        self.send_notification("initialized", json!({}));
        resp
    }

    fn did_open(&mut self, uri: &Url, version: i32, text: &str) {
        self.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri.to_string(),
                    "languageId": "trix",
                    "version": version,
                    "text": text,
                }
            }),
        );
    }

    fn did_change(&mut self, uri: &Url, version: i32, text: &str) {
        self.send_notification(
            "textDocument/didChange",
            json!({
                "textDocument": {
                    "uri": uri.to_string(),
                    "version": version,
                },
                "contentChanges": [
                    { "text": text }
                ]
            }),
        );
    }

    fn read_publish_diagnostics(&mut self) -> Value {
        loop {
            let msg = self.read_message();
            if msg.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
            {
                return msg["params"].clone();
            }
        }
    }

    fn shutdown_and_exit(&mut self) {
        let (resp, _) = self.send_request("shutdown", Value::Null);
        assert!(
            resp.get("error").is_none(),
            "shutdown returned error: {resp}"
        );
        self.send_notification("exit", Value::Null);
        let status = self.child.wait().expect("wait for trix-lsp exit");
        assert!(status.success(), "trix-lsp exited with status: {status}");
    }
}

impl Drop for LspHarness {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Computes LSP (0-based line, 0-based UTF-16 character) for a UTF-8 byte offset in `src`.
fn utf16_pos(src: &str, byte_offset: usize) -> (u32, u32) {
    let prefix = &src[..byte_offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col_utf16 = src[line_start..byte_offset].encode_utf16().count() as u32;
    (line, col_utf16)
}

#[test]
fn initialize_shutdown_exit_lifecycle() {
    let dir = TempDir::new("lifecycle");
    let mut lsp = LspHarness::spawn();
    let init = lsp.initialize(dir.path());
    let caps = &init["result"]["capabilities"];

    assert_eq!(caps["textDocumentSync"], json!(1));
    assert_eq!(caps["hoverProvider"], json!(true));
    assert_eq!(caps["definitionProvider"], json!(true));
    assert_eq!(caps["documentFormattingProvider"], json!(true));
    let triggers = caps["completionProvider"]["triggerCharacters"]
        .as_array()
        .expect("triggerCharacters");
    assert!(triggers.contains(&json!(":")));
    assert!(triggers.contains(&json!(".")));

    lsp.shutdown_and_exit();
}

#[test]
fn did_open_and_did_change_in_memory_diagnostics_with_e0xx_and_hint() {
    let dir = TempDir::new("in_memory_diag");
    let valid_src = "vars(\n  num: x\n)\nmain(\n  attribute:x = 1\n)\n";
    let (_, uri) = dir.write("main.txr", valid_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, valid_src);

    // Introduce an unsaved error in memory only (disk still has valid_src).
    let broken_src = "vars(\n  num: x\n)\nmain(\n  attribute:x = 'texto'\n)\n";
    lsp.did_change(&uri, 2, broken_src);

    let params = lsp.read_publish_diagnostics();
    assert_eq!(params["uri"].as_str(), Some(uri.as_str()));
    let diags = params["diagnostics"].as_array().expect("diagnostics array");
    assert!(!diags.is_empty(), "expected at least one diagnostic");

    let first = &diags[0];
    let code = first["code"].as_str().unwrap_or("");
    assert!(
        code.starts_with("E0"),
        "expected E0xx diagnostic code, got: {first}"
    );
    let msg = first["message"].as_str().unwrap_or("");
    assert!(
        msg.contains("hint:"),
        "expected diagnostic message to contain 'hint:', got: {msg}"
    );

    // Fix in memory -> diagnostics must clear with [].
    lsp.did_change(&uri, 3, valid_src);
    let cleared = lsp.read_publish_diagnostics();
    assert_eq!(cleared["uri"].as_str(), Some(uri.as_str()));
    assert!(
        cleared["diagnostics"].as_array().unwrap().is_empty(),
        "expected empty diagnostics after fix, got: {cleared}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn multifile_imported_diagnostics_and_cleanup() {
    let dir = TempDir::new("multifile_diag");
    let good_models = "struct User(\n  text: name\n)\n\nfn getScore() -> num (\n  return 10\n)\n";
    let main_src = "import './models.txr'\nvars(\n  User: u\n  num: s\n)\nmain(\n  attribute:u.name = 'Ana'\n  attribute:s = getScore()\n)\n";

    let (_, models_uri) = dir.write("models.txr", good_models);
    let (_, main_uri) = dir.write("main.txr", main_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&main_uri, 1, main_src);

    // Break imported models.txr in memory.
    let bad_models = "struct User(\n  text: name\n)\n\nfn getScore() -> num (\n  return 'invalido'\n)\n";
    lsp.did_open(&models_uri, 1, bad_models);

    let params = lsp.read_publish_diagnostics();
    assert_eq!(
        params["uri"].as_str(),
        Some(models_uri.as_str()),
        "expected diagnostic published for imported models.txr URI, got: {params}"
    );
    let diags = params["diagnostics"].as_array().expect("diagnostics array");
    assert!(!diags.is_empty(), "expected error in imported file");
    assert!(
        diags[0]["code"].as_str().unwrap_or("").starts_with("E0"),
        "expected E0xx code in imported file, got: {:?}",
        diags[0]
    );

    // Fix imported models.txr via didChange -> must publish diagnostics: [] for models_uri.
    lsp.did_change(&models_uri, 2, good_models);
    let cleared = lsp.read_publish_diagnostics();
    assert_eq!(
        cleared["uri"].as_str(),
        Some(models_uri.as_str()),
        "expected cleared diagnostics for imported models.txr URI, got: {cleared}"
    );
    assert!(
        cleared["diagnostics"].as_array().unwrap().is_empty(),
        "expected empty diagnostics for imported file after fix, got: {cleared}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn hover_on_variable_fn_and_struct_field() {
    let dir = TempDir::new("hover");
    let src = "\
struct User(
  text: name
  num: age
)

fn double(num: n) -> num (
  return n * 2
)

vars(
  User: current
  num: total
)

main(
  attribute:total = double(current.age)
)
";
    let (_, uri) = dir.write("main.txr", src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, src);

    // 1. Hover on variable `total`
    let var_off = src.find("attribute:total").unwrap() + "attribute:".len();
    let (line, ch) = utf16_pos(src, var_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_var = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_var.contains("num: total"),
        "expected variable hover to mention 'num: total', got: {hover_var}"
    );

    // 2. Hover on function `double`
    let fn_off = src.find("double(current.age)").unwrap();
    let (line, ch) = utf16_pos(src, fn_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_fn = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_fn.contains("fn double(num: n) -> num"),
        "expected fn hover signature, got: {hover_fn}"
    );

    // 3. Hover on struct field `current.age`
    let field_off = src.find("current.age").unwrap() + "current.".len();
    let (line, ch) = utf16_pos(src, field_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_field = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_field.contains("User.age: num"),
        "expected struct field hover 'User.age: num', got: {hover_field}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn goto_definition_across_imported_files() {
    let dir = TempDir::new("goto_def");
    let models_src = "\
struct User(
  text: name
  num: age
)

fn greet(User: u) -> text (
  return u.name
)
";
    let main_src = "\
import './models.txr'

vars(
  User: current
  text: msg
)

main(
  attribute:current.name = 'Ana'
  attribute:msg = greet(current)
)
";
    let (_, models_uri) = dir.write("models.txr", models_src);
    let (_, main_uri) = dir.write("main.txr", main_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&main_uri, 1, main_src);

    // Definition of `greet` in main.txr -> points to models.txr line 5
    let greet_off = main_src.find("greet(current)").unwrap();
    let (line, ch) = utf16_pos(main_src, greet_off);
    let (resp, _) = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    assert_eq!(
        resp["result"]["uri"].as_str(),
        Some(models_uri.as_str()),
        "expected definition of greet in models.txr, got: {resp}"
    );
    assert_eq!(resp["result"]["range"]["start"]["line"], json!(5));

    // Definition of `current.name` -> points to field `name` in models.txr line 1
    let field_off = main_src.find("current.name").unwrap() + "current.".len();
    let (line, ch) = utf16_pos(main_src, field_off);
    let (resp, _) = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    assert_eq!(
        resp["result"]["uri"].as_str(),
        Some(models_uri.as_str()),
        "expected definition of User.name in models.txr, got: {resp}"
    );
    assert_eq!(resp["result"]["range"]["start"]["line"], json!(1));

    lsp.shutdown_and_exit();
}

#[test]
fn completion_after_dot_and_colon() {
    let dir = TempDir::new("completion");
    let valid_src = "\
struct User(
  text: name
  num: age
)

vars(
  User: current
)

main(
  attribute:current.name = 'Ana'
)
";
    let (_, uri) = dir.write("main.txr", valid_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, valid_src);

    // 1. Completion after `.` (struct fields, using resilient last-valid cache)
    let dot_src = "\
struct User(
  text: name
  num: age
)

vars(
  User: current
)

main(
  current.
)
";
    lsp.did_change(&uri, 2, dot_src);
    let dot_off = dot_src.find("current.").unwrap() + "current.".len();
    let (line, ch) = utf16_pos(dot_src, dot_off);
    let (resp, _) = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let labels: Vec<&str> = resp["result"]
        .as_array()
        .expect("completion array")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(
        labels.contains(&"name") && labels.contains(&"age"),
        "expected struct fields name & age, got: {labels:?}"
    );

    // 2. Completion after `:` (stdlib module `text:`)
    let colon_src = "main(\n  text:\n)\n";
    lsp.did_change(&uri, 3, colon_src);
    let colon_off = colon_src.find("text:").unwrap() + "text:".len();
    let (line, ch) = utf16_pos(colon_src, colon_off);
    let (resp, _) = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let labels: Vec<&str> = resp["result"]
        .as_array()
        .expect("completion array")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(
        labels.contains(&"upper") && labels.contains(&"lower") && labels.contains(&"split"),
        "expected stdlib text: actions, got: {labels:?}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn formatting_delegates_to_trix_formatter() {
    let dir = TempDir::new("formatting");
    let unformatted = "vars(\nnum:   x,y\n)\nmain(\nattribute:x=1+2\n)";
    let (_, uri) = dir.write("main.txr", unformatted);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, unformatted);

    let (resp, _) = lsp.send_request(
        "textDocument/formatting",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "options": { "tabSize": 2, "insertSpaces": true }
        }),
    );
    let edits = resp["result"].as_array().expect("formatting edits array");
    assert_eq!(edits.len(), 1, "expected 1 full-document edit");
    let expected = trix::formatter::format_source(unformatted).expect("format_source");
    assert_eq!(edits[0]["newText"].as_str(), Some(expected.as_str()));

    // Syntax error must return empty edits (never wipe buffer).
    let broken = "main(\n  if true then\n";
    lsp.did_change(&uri, 2, broken);
    let (resp, _) = lsp.send_request(
        "textDocument/formatting",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "options": { "tabSize": 2, "insertSpaces": true }
        }),
    );
    assert!(
        resp["result"].as_array().unwrap().is_empty(),
        "expected empty edits on syntax error, got: {resp}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn utf16_columns_with_portuguese_accents_for_diagnostics_hover_and_definition() {
    let dir = TempDir::new("utf16_pt");
    let valid_src = "\
struct Opção(
  text: descrição
)

fn ação(text: título) -> text (
  return título
)

vars(
  Opção: item
  text: saída
)

main(
  attribute:saída = ação(item.descrição)
)
";
    let (_, uri) = dir.write("pt.txr", valid_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, valid_src);

    // Hover on `ação` after accented `attribute:saída = `
    let call_line_start = valid_src.find("  attribute:saída = ação").unwrap();
    let acao_off = valid_src[call_line_start..].find("ação").unwrap() + call_line_start;
    let (line, ch) = utf16_pos(valid_src, acao_off);
    // Sanity check: UTF-8 byte column differs from UTF-16 character column due to `í` in `saída`.
    assert_ne!(acao_off - call_line_start, ch as usize);

    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_val = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_val.contains("fn ação(text: título) -> text"),
        "expected hover for accented fn `ação`, got: {hover_val}"
    );

    // Go-to-definition on `descrição` after `ação(item.` (multiple multi-byte chars on the same line!)
    let desc_off = valid_src[call_line_start..].find("descrição").unwrap() + call_line_start;
    let (d_line, d_ch) = utf16_pos(valid_src, desc_off);
    let (def_resp, _) = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": d_line, "character": d_ch }
        }),
    );
    assert_eq!(def_resp["result"]["uri"].as_str(), Some(uri.as_str()));
    assert_eq!(def_resp["result"]["range"]["start"]["line"], json!(1));
    // Line 1 is `  text: descrição`: `descrição` starts at UTF-16 column 8 (`  text: `).
    assert_eq!(def_resp["result"]["range"]["start"]["character"], json!(8));

    // Diagnostic on a line with Portuguese accents (`ção`, `áéí`) before the error expression.
    let err_src = "\
vars(
  text: ação_áéí
  num: valor
)

main(
  attribute:ação_áéí = 'ok'
  attribute:valor = 'ção áéí'
)
";
    lsp.did_change(&uri, 2, err_src);
    let params = lsp.read_publish_diagnostics();
    let diags = params["diagnostics"].as_array().expect("diagnostics array");
    assert!(!diags.is_empty(), "expected type error diagnostic");

    let err_line_start = err_src.find("  attribute:valor = 'ção áéí'").unwrap();
    let lit_off = err_src[err_line_start..].find("'ção áéí'").unwrap() + err_line_start;
    let (exp_line, exp_start_col) = utf16_pos(err_src, lit_off);
    let (_, exp_end_col) = utf16_pos(err_src, lit_off + "'ção áéí'".len());

    let range = &diags[0]["range"];
    assert_eq!(range["start"]["line"], json!(exp_line));
    // Whether the span points to the whole `attribute:valor = 'ção áéí'` or to `'ção áéí'`,
    // check that the end column is in UTF-16 code units (not UTF-8 bytes!).
    let start_c = range["start"]["character"].as_u64().unwrap() as u32;
    let end_c = range["end"]["character"].as_u64().unwrap() as u32;
    assert!(
        start_c == exp_start_col || start_c == 2,
        "unexpected start UTF-16 col: {start_c} (lit_start={exp_start_col}), diag={:?}",
        diags[0]
    );
    assert_eq!(
        end_c, exp_end_col,
        "expected exact UTF-16 end col {exp_end_col} (not UTF-8 bytes), got {end_c}, diag={:?}",
        diags[0]
    );

    lsp.shutdown_and_exit();
}

#[test]
fn dom_module_completion_hover_and_zero_false_positive_e039() {
    let dir = TempDir::new("dom_lsp");
    let dom_src = "\
vars(
  text: choice
)

main(
  dom:appendCss('.box { color: #E63946; }')
  attribute:choice = dom:waitClick(['#btn-ok', '#btn-cancel'])
)

load:main()
";
    let (_, uri) = dir.write("app.txr", dom_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&uri, 1, dom_src);

    // 1. Hover on `dom:appendCss`
    let append_css_off = dom_src.find("appendCss").unwrap();
    let (line, ch) = utf16_pos(dom_src, append_css_off);
    let (resp, notifs) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    // Ensure no E039 false positive was published for dom: file without file:/console:read*
    for n in &notifs {
        if n.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics") {
            let diags = n["params"]["diagnostics"].as_array().expect("diagnostics");
            assert!(
                diags.is_empty(),
                "expected zero diagnostics (no E039 false positive) for dom: file, got: {diags:?}"
            );
        }
    }
    let hover_css = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_css.contains("dom:appendCss"),
        "expected hover for dom:appendCss, got: {hover_css}"
    );

    // 2. Hover on `dom:waitClick`
    let wait_click_off = dom_src.find("waitClick").unwrap();
    let (line, ch) = utf16_pos(dom_src, wait_click_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_click = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_click.contains("dom:waitClick"),
        "expected hover for dom:waitClick, got: {hover_click}"
    );

    // 3. Completion after `dom:`
    let comp_src = "main(\n  dom:\n)\n";
    lsp.did_change(&uri, 2, comp_src);
    let comp_off = comp_src.find("dom:").unwrap() + "dom:".len();
    let (line, ch) = utf16_pos(comp_src, comp_off);
    let (resp, _) = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let labels: Vec<&str> = resp["result"]
        .as_array()
        .expect("completion array")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    for expected in [
        "setHtml",
        "setText",
        "appendHtml",
        "appendCss",
        "setCss",
        "remove",
        "value",
        "setValue",
        "addClass",
        "removeClass",
        "waitEvent",
        "waitClick",
    ] {
        assert!(
            labels.contains(&expected),
            "expected dom:{expected} in completion, got: {labels:?}"
        );
    }

    lsp.shutdown_and_exit();
}

#[test]
fn extern_completion_hover_and_cross_file_definition() {
    let dir = TempDir::new("extern_cross_file");
    let bindings_src = "\
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
  fn notify(text: msg)
)
";
    let main_src = "\
import './bindings.txr'

vars(
  num: clamped
  text: label
)

main(
  attribute:clamped = helper:clamp(150, 0, 100)
  attribute:label = helper:fetchLabel('trix-17')
  helper:notify('ok')
)
";
    let (_, bindings_uri) = dir.write("bindings.txr", bindings_src);
    let (_, main_uri) = dir.write("main.txr", main_src);

    let mut lsp = LspHarness::spawn();
    lsp.initialize(dir.path());
    lsp.did_open(&main_uri, 1, main_src);

    // 1. Hover on `helper:fetchLabel` (the function name).
    let fetch_off = main_src.find("fetchLabel").unwrap();
    let (line, ch) = utf16_pos(main_src, fetch_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_fn = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_fn.contains("async fn fetchLabel(text: id) -> text"),
        "expected async extern fn signature in hover, got: {hover_fn}"
    );
    assert!(
        hover_fn.contains("extern './helper.mjs' as helper"),
        "expected extern specifier/alias in hover, got: {hover_fn}"
    );

    // 2. Hover on `helper` alias before `:`.
    let helper_off = main_src.find("helper:clamp").unwrap();
    let (line, ch) = utf16_pos(main_src, helper_off);
    let (resp, _) = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let hover_alias = resp["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_alias.contains("extern './helper.mjs' as helper"),
        "expected extern module signature in alias hover, got: {hover_alias}"
    );
    assert!(
        hover_alias.contains("fn clamp(num: val, num: min, num: max) -> num"),
        "expected clamp signature in alias hover, got: {hover_alias}"
    );

    // 3. Go-to-definition on `helper:fetchLabel` -> jumps to bindings.txr line 2.
    let (line, ch) = utf16_pos(main_src, fetch_off);
    let (resp, _) = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let def_uri = resp["result"]["uri"].as_str().unwrap_or("");
    let def_line = resp["result"]["range"]["start"]["line"].as_u64().unwrap_or(999);
    assert_eq!(
        def_uri,
        bindings_uri.as_str(),
        "expected cross-file goto-definition to bindings.txr, got: {resp}"
    );
    assert_eq!(
        def_line, 2,
        "expected fetchLabel definition on line 2 of bindings.txr, got: {resp}"
    );

    // 4. Go-to-definition on `helper` alias -> jumps to bindings.txr line 0.
    let (line, ch) = utf16_pos(main_src, helper_off);
    let (resp, _) = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let alias_def_uri = resp["result"]["uri"].as_str().unwrap_or("");
    let alias_def_line = resp["result"]["range"]["start"]["line"].as_u64().unwrap_or(999);
    assert_eq!(
        alias_def_uri,
        bindings_uri.as_str(),
        "expected alias goto-definition to bindings.txr, got: {resp}"
    );
    assert_eq!(
        alias_def_line, 0,
        "expected helper alias definition on line 0 of bindings.txr, got: {resp}"
    );

    // 5. Completion after `helper:` (even mid-edit while incomplete).
    let comp_src = "\
import './bindings.txr'

main(
  helper:
)
";
    lsp.did_change(&main_uri, 2, comp_src);
    let comp_off = comp_src.find("helper:").unwrap() + "helper:".len();
    let (line, ch) = utf16_pos(comp_src, comp_off);
    let (resp, _) = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": main_uri.to_string() },
            "position": { "line": line, "character": ch }
        }),
    );
    let items = resp["result"].as_array().expect("completion array");
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["clamp", "fetchLabel", "notify"],
        "expected extern functions in declaration order, got: {labels:?}"
    );
    let fetch_item = items
        .iter()
        .find(|i| i["label"].as_str() == Some("fetchLabel"))
        .unwrap();
    assert_eq!(
        fetch_item["detail"].as_str(),
        Some("async fn fetchLabel(text: id) -> text")
    );
    let notify_item = items
        .iter()
        .find(|i| i["label"].as_str() == Some("notify"))
        .unwrap();
    assert_eq!(
        notify_item["detail"].as_str(),
        Some("fn notify(text: msg) -> void")
    );

    lsp.shutdown_and_exit();
}
