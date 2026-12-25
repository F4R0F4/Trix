use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::{codegen, semantic, Target};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

fn compile_for(src: &str, target: Target) -> String {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    let ctx = semantic::analyze_for_target(&program, target).expect("semantica ok");
    codegen::javascript::generate_for_target(&program, &ctx, target)
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(name: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_v13_file_{pid}_{id}_{name}"));
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_v13_dir_{pid}_{id}_{label}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("criar dir temporario");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ChildGuard {
    child: Child,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child }
    }

    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

fn http_get(port: u16, path: &str) -> (u16, String, String) {
    let mut stream =
        TcpStream::connect(("127.0.0.1", port)).expect("conectar ao trix dev server");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("enviar GET");
    stream.flush().expect("flush GET");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("ler resposta HTTP");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("resposta HTTP com separador de headers");
    let status_line = head.lines().next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("status HTTP valido");
    (status_code, head.to_string(), body.to_string())
}

fn wait_for_server(port: u16, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("trix dev server não ficou pronto na porta {port} dentro de {timeout:?}");
}

#[test]
fn treeshake_print_only_omits_fs_and_readline() {
    let src = r#"
main(
  console:printLine('hello treeshake')
)

load:main()
"#;
    let js = compile_for(src, Target::Node);

    assert!(js.contains("const _console ="));
    for forbidden in [
        "node:fs/promises",
        "const _file",
        "node:readline",
        "const _rl",
        "function _question",
        "_console.close()",
    ] {
        assert!(
            !js.contains(forbidden),
            "bundle só com console:printLine não deve conter `{forbidden}`:\n{js}"
        );
    }
}

#[test]
fn treeshake_file_only_includes_fs_and_omits_console_readline() {
    let src = r#"
vars(
  bool: ok
)

main(
  file:write('/tmp/trix_v13_unused.txt', 'abc')
  attribute:ok = file:exists('/tmp/trix_v13_unused.txt')
)

load:main()
"#;
    let js = compile_for(src, Target::Node);

    assert!(js.contains("node:fs/promises"));
    assert!(js.contains("const _file ="));
    for forbidden in ["node:readline", "const _rl", "const _console"] {
        assert!(
            !js.contains(forbidden),
            "bundle só com file:* não deve conter `{forbidden}`:\n{js}"
        );
    }
}

#[test]
fn treeshake_minimal_program_omits_all_runtime_modules_and_node_imports() {
    let src = r#"
vars(
  num: x
)

main(
  attribute:x = 42
)

load:main()
"#;
    let js = compile_for(src, Target::Node);

    for forbidden in [
        "_math",
        "_text",
        "_json",
        "_convert",
        "_file",
        "_time",
        "_http",
        "_map",
        "_list",
        "_console",
        "node:",
    ] {
        assert!(
            !js.contains(forbidden),
            "bundle mínimo não deve conter `{forbidden}`:\n{js}"
        );
    }
}

#[test]
fn treeshake_list_only_includes_list_omits_map_and_runs_in_node() {
    let src = r#"
vars(
  list<num>: xs
  num: first, total
)

main(
  attribute:xs = [10, 20, 30]
  list:push(xs, 40)
  attribute:first = xs[0]
  attribute:total = first + xs[3]
  console:printLine('total=' total ', len=' list:len(xs))
)

load:main()
"#;
    let js = compile_for(src, Target::Node);

    assert!(js.contains("const _list ="));
    assert!(
        !js.contains("const _map"),
        "bundle só com list: não deve conter _map:\n{js}"
    );
    assert!(!js.contains("node:"));

    let mjs = TempFile::new("list_only.mjs");
    fs::write(&mjs.path, &js).expect("gravar .mjs");
    let out = Command::new("node")
        .arg(&mjs.path)
        .output()
        .expect("executar node");
    assert!(
        out.status.success(),
        "node falhou:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("total=50, len=4"),
        "saída inesperada: {stdout}"
    );
}

#[test]
fn target_web_emits_zero_node_imports_and_exports_work_in_esm() {
    let src = r#"
struct Item(
  text: name
  num: price
)

fn doublePrice(num: x) -> num (
  return math:round(x * 2)
)

fn describe(Item: it) -> text (
  return text:join([text:upper(it.name), convert:toText(it.price)], ':')
)

vars(
  map<text, Item>: catalog
  list<num>: nums
  num: count, doubled, stamped
  text: summary, encoded
  Item: restored
)

let (map:len(catalog) = count)
let (doublePrice(count) = doubled)

init(
  attribute:catalog = map('book' = Item(name = 'trix', price = 42))
  attribute:nums = [1, 2, 3]
  attribute:stamped = time:now()
  attribute:encoded = json:stringify(catalog['book'])
  attribute:restored = json:parse(encoded)
  attribute:summary = describe(restored)
  console:printLine('web-init:' summary)
)

addExtra(text: key, text: rawPrice)(
  vars(
    num: price
  )
  attribute:price = convert:toNum(rawPrice)
  map:set(catalog, key, Item(name = key, price = price))
)

load:init()
"#;
    let js = compile_for(src, Target::Web);

    assert!(
        !js.contains("node:"),
        "bundle --target=web não pode conter imports node:*:\n{js}"
    );
    assert!(js.contains("export const load ="));
    assert!(js.contains("export const kill ="));
    assert!(js.contains("export { state,"));

    let mjs = TempFile::new("target_web_full.mjs");
    fs::write(&mjs.path, &js).expect("gravar .mjs web");
    let url = format!("file://{}", mjs.path.display());

    let script = format!(
        r#"
import {{ state, load, kill, doublePrice, describe }} from '{url}';
if (state.count !== 1) throw new Error('count inicial esperado 1, obtido ' + state.count);
if (state.doubled !== 2) throw new Error('doubled inicial esperado 2, obtido ' + state.doubled);
if (state.summary !== 'TRIX:42') throw new Error('summary inesperado: ' + state.summary);
if (state.stamped <= 0) throw new Error('time:now invalido');
if (doublePrice(12.4) !== 25) throw new Error('fn pura doublePrice falhou');
if (describe({{ name: 'ok', price: 7 }}) !== 'OK:7') throw new Error('fn pura describe falhou');
await load.addExtra('pen', '9,5');
if (state.count !== 2 || state.doubled !== 4) throw new Error('load.addExtra nao atualizou let reativo');
if (state.catalog.get('pen').price !== 9.5) throw new Error('convert:toNum falhou');
kill.init();
kill.addExtra();
console.log('ESM_WEB_OK:' + state.count + ':' + state.doubled);
"#
    );

    let out = Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .output()
        .expect("executar node --input-type=module");
    assert!(
        out.status.success(),
        "execução ESM falhou:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("ESM_WEB_OK:2:4"),
        "saída ESM inesperada: {stdout}"
    );
}

#[test]
fn target_web_rejects_file_and_console_reads_with_e039_in_text_and_json() {
    let cases = [
        (
            "file_read.txr",
            "vars(\n  text: s\n)\nmain(\n  attribute:s = file:read('a.txt')\n)\n",
        ),
        (
            "console_read.txr",
            "vars(\n  text: s\n)\nmain(\n  attribute:s = console:read('name: ')\n)\n",
        ),
        (
            "console_read_num.txr",
            "vars(\n  num: n\n)\nmain(\n  attribute:n = console:readNum('n: ')\n)\n",
        ),
        (
            "console_read_key.txr",
            "vars(\n  char: k\n)\nmain(\n  attribute:k = console:readKey('k: ')\n)\n",
        ),
    ];

    for (name, src) in cases {
        let txr = TempFile::new(name);
        fs::write(&txr.path, src).expect("gravar txr");

        // Modo texto
        let text_out = Command::new(trix_bin())
            .args(["check", "--target=web"])
            .arg(&txr.path)
            .output()
            .expect("executar trix check --target=web");
        assert!(
            !text_out.status.success(),
            "check --target=web deveria falhar para {name}"
        );
        let stderr = String::from_utf8_lossy(&text_out.stderr);
        assert!(
            stderr.contains("E039") && stderr.contains("hint:"),
            "esperado E039 + hint no modo texto para {name}, obtido:\n{stderr}"
        );

        // Modo JSON
        let json_out = Command::new(trix_bin())
            .args(["check", "--json", "--target=web"])
            .arg(&txr.path)
            .output()
            .expect("executar trix check --json --target=web");
        assert!(
            !json_out.status.success(),
            "check --json --target=web deveria falhar para {name}"
        );
        let stdout = String::from_utf8_lossy(&json_out.stdout);
        assert!(
            stdout.contains("\"ok\":false")
                && stdout.contains("\"code\":\"E039\"")
                && stdout.contains("\"hint\":"),
            "esperado JSON com E039 + hint para {name}, obtido:\n{stdout}"
        );
    }
}

#[test]
fn trix_dev_end_to_end_serves_rebuilds_blocks_traversal_and_recovers_from_error() {
    let dir = TempDir::new("dev_e2e");
    let app_txr = dir.path.join("app.txr");
    let index_html = dir.path.join("index.html");

    fs::write(
        &index_html,
        "<!doctype html><html><body><h1>Dev E2E</h1></body></html>\n",
    )
    .expect("gravar index.html");

    let v1 = r#"
fn versionTag() -> text (
  return 'VERSION_ONE'
)

vars(
  text: label
)

main(
  attribute:label = versionTag()
)

load:main()
"#;
    fs::write(&app_txr, v1).expect("gravar app.txr v1");

    // Aloca porta livre temporária
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("alocar porta livre");
        listener.local_addr().expect("local_addr").port()
    };

    let child = Command::new(trix_bin())
        .args(["dev"])
        .arg(&app_txr)
        .args(["--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawnar trix dev");
    let mut server = ChildGuard::new(child);

    wait_for_server(port, Duration::from_secs(5));

    // 1. GET / retorna 200 com script SSE injetado
    let (status_root, head_root, body_root) = http_get(port, "/");
    assert_eq!(status_root, 200, "GET / falhou: {head_root}");
    assert!(
        body_root.contains("<script>new EventSource('/__trix_events')"),
        "HTML servido não contém script de live reload:\n{body_root}"
    );

    // 2. GET /dist/app.mjs retorna 200 com Content-Type JS, zero node:* e VERSION_ONE
    let (status_js, head_js, body_js) = http_get(port, "/dist/app.mjs");
    assert_eq!(status_js, 200, "GET /dist/app.mjs falhou: {head_js}");
    assert!(
        head_js.to_ascii_lowercase().contains("javascript"),
        "Content-Type esperado JS, obtido:\n{head_js}"
    );
    assert!(!body_js.contains("node:"), "bundle web contém node:*");
    assert!(
        body_js.contains("VERSION_ONE"),
        "esperado VERSION_ONE no bundle inicial:\n{body_js}"
    );

    // 3. Path traversal -> 403
    let (status_trav, _, _) = http_get(port, "/../Cargo.toml");
    assert_eq!(status_trav, 403, "path traversal deveria retornar 403");

    // 4. Alterar app.txr -> rebuild automático
    thread::sleep(Duration::from_millis(50));
    let v2 = r#"
fn versionTag() -> text (
  return 'VERSION_TWO_REBUILT'
)

vars(
  text: label
)

main(
  attribute:label = versionTag()
)

load:main()
"#;
    fs::write(&app_txr, v2).expect("gravar app.txr v2");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut rebuilt = false;
    while Instant::now() < deadline {
        let (st, _, body) = http_get(port, "/dist/app.mjs");
        if st == 200 && body.contains("VERSION_TWO_REBUILT") {
            rebuilt = true;
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }
    assert!(rebuilt, "trix dev não recompilou app.txr para VERSION_TWO_REBUILT");

    // 5. Introduzir erro proposital -> servidor NÃO cai
    thread::sleep(Duration::from_millis(50));
    let broken = "vars(\n  num: x\n)\nmain(\n  attribute:x = file:read('forbidden.txt')\n)\n";
    fs::write(&app_txr, broken).expect("gravar app.txr com erro");

    thread::sleep(Duration::from_millis(550));
    assert!(
        server.try_wait().expect("try_wait").is_none(),
        "trix dev caiu após erro de compilação"
    );
    let (status_after_err, _, _) = http_get(port, "/");
    assert_eq!(
        status_after_err, 200,
        "GET / deveria continuar respondendo 200 após erro de compilação"
    );

    // 6. Corrigir app.txr -> servidor recupera e recompila
    thread::sleep(Duration::from_millis(50));
    let v3 = r#"
fn versionTag() -> text (
  return 'VERSION_THREE_RECOVERED'
)

vars(
  text: label
)

main(
  attribute:label = versionTag()
)

load:main()
"#;
    fs::write(&app_txr, v3).expect("gravar app.txr v3");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut recovered = false;
    while Instant::now() < deadline {
        let (st, _, body) = http_get(port, "/dist/app.mjs");
        if st == 200 && body.contains("VERSION_THREE_RECOVERED") {
            recovered = true;
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }
    assert!(
        recovered,
        "trix dev não recuperou e recompilou após correção de app.txr"
    );

    server.stop();
}
