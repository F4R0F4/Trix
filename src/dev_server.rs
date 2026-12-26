use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::{codegen, loader, semantic, Target};

const RELOAD_SCRIPT: &str =
    "<script>new EventSource('/__trix_events').onmessage = () => location.reload();</script>";
const WATCH_POLL_INTERVAL: Duration = Duration::from_millis(200);
const SSE_POLL_INTERVAL: Duration = Duration::from_millis(150);

type MtimeSnapshot = BTreeMap<PathBuf, Option<SystemTime>>;

fn resolve_project_root(entry_path: &str) -> PathBuf {
    let raw_root = match Path::new(entry_path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::canonicalize(&raw_root).unwrap_or(raw_root)
}

fn resolve_output_path(entry_path: &str, project_root: &Path) -> PathBuf {
    let stem = Path::new(entry_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    project_root.join("dist").join(format!("{stem}.mjs"))
}

fn resolve_watch_path(project_root: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_root.join(path)
    };
    fs::canonicalize(&joined).unwrap_or(joined)
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn snapshot_paths(paths: &[PathBuf]) -> MtimeSnapshot {
    let mut snap = BTreeMap::new();
    for path in paths {
        snap.insert(path.clone(), file_mtime(path));
    }
    snap
}

fn snapshot_static_files(project_root: &Path) -> MtimeSnapshot {
    let mut snap = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(project_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_html_or_css = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("css"))
                .unwrap_or(false);
            if is_html_or_css {
                let canon = fs::canonicalize(&path).unwrap_or(path);
                let mtime = file_mtime(&canon);
                snap.insert(canon, mtime);
            }
        }
    }
    snap
}

fn merge_txr_paths(entry_watch: &Path, discovered: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = BTreeMap::<PathBuf, ()>::new();
    out.insert(entry_watch.to_path_buf(), ());
    for path in discovered {
        out.insert(path, ());
    }
    out.into_keys().collect()
}

fn sourcemap_output_path(output_path: &Path) -> PathBuf {
    let mut os = output_path.as_os_str().to_os_string();
    os.push(".map");
    PathBuf::from(os)
}

fn find_companion_binary(name: &str) -> PathBuf {
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let candidate = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&exe_name)));
    match candidate {
        Some(path) if path.is_file() => path,
        _ => PathBuf::from(name),
    }
}

fn compile_web_detailed(
    entry_path: &str,
    project_root: &Path,
    output_path: &Path,
    enable_sourcemap: bool,
    wasm: bool,
) -> Result<Vec<PathBuf>, (String, Option<Vec<PathBuf>>)> {
    let (program, source_map) =
        loader::load_program(entry_path).map_err(|e| (e.message, None))?;

    let watched_files: Vec<PathBuf> = source_map
        .files
        .iter()
        .map(|f| resolve_watch_path(project_root, &f.path))
        .collect();

    if wasm {
        let mut cmd = Command::new(find_companion_binary("trix-wasm"));
        cmd.arg("build")
            .arg(entry_path)
            .arg(output_path)
            .arg("--target=web");
        if !enable_sourcemap {
            cmd.arg("--no-sourcemap");
        }
        let output = cmd.output().map_err(|e| {
            let msg = if e.kind() == io::ErrorKind::NotFound {
                "Erro: binário 'trix-wasm' não encontrado ao lado de 'trix' nem no PATH.\nInstale com: cargo install --path crates/trix-wasm".to_string()
            } else {
                format!("Erro ao executar 'trix-wasm': {e}")
            };
            (msg, Some(watched_files.clone()))
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let msg = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!(
                    "Erro: 'trix-wasm' retornou status {}",
                    output.status.code().unwrap_or(1)
                )
            };
            return Err((msg, Some(watched_files)));
        }
        return Ok(watched_files);
    }

    let ctx = semantic::analyze_for_target(&program, Target::Web).map_err(|errs| {
        let formatted: Vec<String> = errs
            .into_iter()
            .map(|e| {
                source_map.format_structured_diagnostic(
                    "Erro semântico",
                    e.code,
                    e.span,
                    &e.message,
                    e.hint.as_deref(),
                )
            })
            .collect();
        (formatted.join("\n"), Some(watched_files.clone()))
    })?;

    let options = codegen::javascript::CodegenOptions {
        source_map: enable_sourcemap,
        generated_file: output_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string),
        output_dir: output_path.parent().map(Path::to_path_buf),
        loader_source_map: Some(&source_map),
        ..Default::default()
    };
    let generated = codegen::javascript::generate_with_options(&program, &ctx, Target::Web, &options);

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            (
                format!("Erro ao criar diretório '{}': {e}", parent.display()),
                Some(watched_files.clone()),
            )
        })?;
    }

    fs::write(output_path, generated.code).map_err(|e| {
        (
            format!("Erro ao escrever '{}': {e}", output_path.display()),
            Some(watched_files.clone()),
        )
    })?;

    if let Some(map_json) = generated.source_map {
        let map_path = sourcemap_output_path(output_path);
        fs::write(&map_path, map_json).map_err(|e| {
            (
                format!("Erro ao escrever '{}': {e}", map_path.display()),
                Some(watched_files.clone()),
            )
        })?;
    }

    Ok(watched_files)
}

#[allow(dead_code)]
fn compile_web(entry_path: &str, output_path: &Path) -> Result<Vec<PathBuf>, String> {
    let project_root = resolve_project_root(entry_path);
    compile_web_detailed(entry_path, &project_root, output_path, true, false)
        .map_err(|(msg, _)| msg)
}

#[allow(clippy::too_many_arguments)]
fn spawn_watcher(
    entry_path: String,
    project_root: PathBuf,
    output_path: PathBuf,
    entry_watch: PathBuf,
    initial_txr: Vec<PathBuf>,
    reload_version: Arc<AtomicU64>,
    enable_sourcemap: bool,
    wasm: bool,
) {
    thread::spawn(move || {
        let mut txr_paths = merge_txr_paths(&entry_watch, initial_txr);
        let mut txr_snap = snapshot_paths(&txr_paths);
        let mut static_snap = snapshot_static_files(&project_root);

        loop {
            thread::sleep(WATCH_POLL_INTERVAL);

            let current_txr_snap = snapshot_paths(&txr_paths);
            let current_static_snap = snapshot_static_files(&project_root);

            let txr_changed = current_txr_snap != txr_snap;
            let static_changed = current_static_snap != static_snap;

            if txr_changed {
                match compile_web_detailed(
                    &entry_path,
                    &project_root,
                    &output_path,
                    enable_sourcemap,
                    wasm,
                ) {
                    Ok(discovered) => {
                        txr_paths = merge_txr_paths(&entry_watch, discovered);
                        txr_snap = snapshot_paths(&txr_paths);
                        reload_version.fetch_add(1, Ordering::SeqCst);
                        println!("[trix dev] Recompilado: {}", output_path.display());
                        let _ = io::stdout().flush();
                    }
                    Err((err, maybe_files)) => {
                        if let Some(discovered) = maybe_files {
                            txr_paths = merge_txr_paths(&entry_watch, discovered);
                        }
                        txr_snap = snapshot_paths(&txr_paths);
                        eprintln!("{err}");
                        let _ = io::stderr().flush();
                    }
                }
            } else if static_changed {
                reload_version.fetch_add(1, Ordering::SeqCst);
            }

            if static_changed {
                static_snap = current_static_snap;
            }
        }
    });
}

fn parse_request_line(line: &str) -> Result<(&str, &str), &'static str> {
    let line = line.trim_end_matches(&['\r', '\n'][..]);
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("400 Bad Request")?;
    let target = parts.next().ok_or("400 Bad Request")?;
    let _version = parts.next().ok_or("400 Bad Request")?;
    if method != "GET" {
        return Err("405 Method Not Allowed");
    }
    Ok((method, target))
}

fn strip_query_and_fragment(target: &str) -> &str {
    let no_frag = target.split('#').next().unwrap_or(target);
    no_frag.split('?').next().unwrap_or(no_frag)
}

fn percent_decode(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(());
            }
            let hi = hex_val(bytes[i + 1]).ok_or(())?;
            let lo = hex_val(bytes[i + 2]).ok_or(())?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn sanitize_relative_path(raw_path: &str) -> Result<PathBuf, &'static str> {
    if raw_path == "/" {
        return Ok(PathBuf::from("index.html"));
    }
    let decoded = percent_decode(raw_path).map_err(|_| "400 Bad Request")?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return Err("403 Forbidden");
    }
    let stripped = decoded.strip_prefix('/').unwrap_or(&decoded);
    if stripped.is_empty() {
        return Ok(PathBuf::from("index.html"));
    }
    let rel = Path::new(stripped);
    if rel.is_absolute() {
        return Err("403 Forbidden");
    }
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("403 Forbidden");
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Ok(PathBuf::from("index.html"));
    }
    Ok(clean)
}

fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("mjs") | Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("map") => "application/json; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn is_html_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("html"))
        .unwrap_or(false)
}

fn inject_reload_script(html: &[u8]) -> Vec<u8> {
    let needle = b"</body>";
    // `</body>` é ASCII puro; em UTF-8 bytes 0x00..=0x7F nunca colidem com sequências multibyte.
    let insert_pos = html
        .windows(needle.len())
        .rposition(|w| w.eq_ignore_ascii_case(needle));

    let script = RELOAD_SCRIPT.as_bytes();
    let mut out = Vec::with_capacity(html.len() + script.len() + 1);
    match insert_pos {
        Some(pos) => {
            out.extend_from_slice(&html[..pos]);
            out.extend_from_slice(script);
            out.extend_from_slice(&html[pos..]);
        }
        None => {
            out.extend_from_slice(html);
            out.extend_from_slice(script);
        }
    }
    out
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_error_response(stream: &mut TcpStream, status: &str) {
    let body = format!("{status}\n");
    let _ = write_http_response(stream, status, "text/plain; charset=utf-8", body.as_bytes());
}

fn handle_sse(stream: &mut TcpStream, reload_version: &Arc<AtomicU64>) {
    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n: connected\n\n";
    if stream.write_all(header.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }

    let mut last_version = reload_version.load(Ordering::SeqCst);
    loop {
        thread::sleep(SSE_POLL_INTERVAL);
        let current = reload_version.load(Ordering::SeqCst);
        if current > last_version {
            last_version = current;
            if stream.write_all(b"data: reload\n\n").is_err() || stream.flush().is_err() {
                return;
            }
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    project_root: &Path,
    reload_version: &Arc<AtomicU64>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut request_line = String::new();
    match reader.read_line(&mut request_line) {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }

    // Drena os headers HTTP até a linha vazia.
    let mut header_line = String::new();
    loop {
        header_line.clear();
        match reader.read_line(&mut header_line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if header_line == "\r\n" || header_line == "\n" {
                    break;
                }
            }
        }
    }

    let (_method, target) = match parse_request_line(&request_line) {
        Ok(parsed) => parsed,
        Err(status) => {
            write_error_response(&mut stream, status);
            return;
        }
    };

    let clean_target = strip_query_and_fragment(target);
    if clean_target == "/__trix_events" {
        handle_sse(&mut stream, reload_version);
        return;
    }

    let rel_path = match sanitize_relative_path(clean_target) {
        Ok(p) => p,
        Err(status) => {
            write_error_response(&mut stream, status);
            return;
        }
    };

    let candidate = project_root.join(&rel_path);
    if !candidate.exists() {
        write_error_response(&mut stream, "404 Not Found");
        return;
    }

    let canon_root = fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let canon_candidate = match fs::canonicalize(&candidate) {
        Ok(p) => p,
        Err(_) => {
            write_error_response(&mut stream, "404 Not Found");
            return;
        }
    };

    if !canon_candidate.starts_with(&canon_root) {
        write_error_response(&mut stream, "403 Forbidden");
        return;
    }

    if !canon_candidate.is_file() {
        write_error_response(&mut stream, "404 Not Found");
        return;
    }

    let bytes = match fs::read(&canon_candidate) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            write_error_response(&mut stream, "404 Not Found");
            return;
        }
        Err(_) => {
            write_error_response(&mut stream, "500 Internal Server Error");
            return;
        }
    };

    let mime = content_type_for(&canon_candidate);
    let body = if is_html_file(&canon_candidate) {
        inject_reload_script(&bytes)
    } else {
        bytes
    };

    let _ = write_http_response(&mut stream, "200 OK", mime, &body);
}

pub fn run_dev_server(entry_path: &str, port: u16) -> Result<(), String> {
    run_dev_server_with_options(entry_path, port, false, false)
}

pub fn run_dev_server_with_options(
    entry_path: &str,
    port: u16,
    no_sourcemap: bool,
    wasm: bool,
) -> Result<(), String> {
    let enable_sourcemap = !no_sourcemap;
    let project_root = resolve_project_root(entry_path);
    let output_path = resolve_output_path(entry_path, &project_root);
    let entry_watch = resolve_watch_path(&project_root, entry_path);

    let initial_txr = match compile_web_detailed(
        entry_path,
        &project_root,
        &output_path,
        enable_sourcemap,
        wasm,
    ) {
        Ok(files) => {
            println!("[trix dev] Compilado: {}", output_path.display());
            let _ = io::stdout().flush();
            files
        }
        Err((err, maybe_files)) => {
            eprintln!("{err}");
            let _ = io::stderr().flush();
            maybe_files.unwrap_or_default()
        }
    };

    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("Erro ao iniciar servidor em 127.0.0.1:{port}: {e}"))?;

    let reload_version = Arc::new(AtomicU64::new(0));
    spawn_watcher(
        entry_path.to_string(),
        project_root.clone(),
        output_path,
        entry_watch,
        initial_txr,
        Arc::clone(&reload_version),
        enable_sourcemap,
        wasm,
    );

    println!("Trix dev server rodando em http://127.0.0.1:{port}");
    let _ = io::stdout().flush();

    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        let root = project_root.clone();
        let version = Arc::clone(&reload_version);
        thread::spawn(move || handle_connection(stream, &root, &version));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injects_reload_script_before_closing_body_case_insensitive() {
        let html = b"<html><body><h1>Ol\xc3\xa1</h1></BODY></html>";
        let out = String::from_utf8(inject_reload_script(html)).unwrap();
        let script_pos = out.find(RELOAD_SCRIPT).unwrap();
        let body_pos = out.find("</BODY>").unwrap();
        assert!(script_pos < body_pos);
    }

    #[test]
    fn appends_reload_script_when_no_closing_body() {
        let html = b"<h1>Hello</h1>";
        let out = String::from_utf8(inject_reload_script(html)).unwrap();
        assert!(out.ends_with(RELOAD_SCRIPT));
    }

    #[test]
    fn sanitizes_paths_and_rejects_traversal() {
        assert_eq!(
            sanitize_relative_path("/").unwrap(),
            PathBuf::from("index.html")
        );
        assert_eq!(
            sanitize_relative_path("/dist/app.mjs").unwrap(),
            PathBuf::from("dist/app.mjs")
        );
        assert_eq!(
            sanitize_relative_path("/my%20file.html").unwrap(),
            PathBuf::from("my file.html")
        );
        assert_eq!(sanitize_relative_path("/../secret.txt"), Err("403 Forbidden"));
        assert_eq!(
            sanitize_relative_path("/%2e%2e/secret.txt"),
            Err("403 Forbidden")
        );
        assert_eq!(sanitize_relative_path("/a\\b"), Err("403 Forbidden"));
        assert_eq!(sanitize_relative_path("/%00foo"), Err("403 Forbidden"));
        assert_eq!(sanitize_relative_path("/bad%ZZ"), Err("400 Bad Request"));
    }

    #[test]
    fn strips_query_and_fragment() {
        assert_eq!(strip_query_and_fragment("/app.mjs?v=1#top"), "/app.mjs");
        assert_eq!(strip_query_and_fragment("/__trix_events?t=1"), "/__trix_events");
    }

    #[test]
    fn maps_content_types() {
        assert_eq!(
            content_type_for(Path::new("index.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            content_type_for(Path::new("app.mjs")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            content_type_for(Path::new("app.mjs.map")),
            "application/json; charset=utf-8"
        );
        assert_eq!(
            content_type_for(Path::new("style.css")),
            "text/css; charset=utf-8"
        );
        assert_eq!(
            content_type_for(Path::new("mod.wasm")),
            "application/wasm"
        );
        assert_eq!(
            content_type_for(Path::new("unknown.bin")),
            "application/octet-stream"
        );
    }

    #[test]
    fn parses_request_line() {
        assert_eq!(
            parse_request_line("GET /index.html HTTP/1.1\r\n").unwrap(),
            ("GET", "/index.html")
        );
        assert_eq!(
            parse_request_line("POST /submit HTTP/1.1\r\n"),
            Err("405 Method Not Allowed")
        );
        assert_eq!(parse_request_line("BROKEN\r\n"), Err("400 Bad Request"));
    }
}
