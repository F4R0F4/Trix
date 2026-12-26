use std::fs;
use std::path::{Component, Path};

/// Returns the HTTP `Content-Type` header value for a file path based on its extension.
pub fn mime_type_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    match ext.as_deref() {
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

/// Decodes `%XX` percent-encoded sequences and rejects malformed sequences or invalid UTF-8.
pub fn percent_decode(input: &str) -> Result<String, ()> {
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
        b'a'..=b'f' => Some(10 + (b - b'a')),
        b'A'..=b'F' => Some(10 + (b - b'A')),
        _ => None,
    }
}

/// Extracts the path portion from a `trix://localhost/...` (or path-only) URI,
/// stripping fragment (`#...`) and query (`?...`).
fn extract_raw_path(uri: &str) -> &str {
    let no_frag = uri.split('#').next().unwrap_or(uri);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);

    if let Some(rest) = no_query.strip_prefix("trix://") {
        match rest.find('/') {
            Some(idx) => &rest[idx..],
            None => "/",
        }
    } else if let Some(rest) = no_query.strip_prefix("http://").or_else(|| no_query.strip_prefix("https://")) {
        match rest.find('/') {
            Some(idx) => &rest[idx..],
            None => "/",
        }
    } else {
        no_query
    }
}

fn is_unsafe_relative_path(decoded: &str) -> bool {
    if decoded.contains('\0') || decoded.contains('\\') {
        return true;
    }

    if decoded.starts_with('/') {
        return true;
    }

    for comp in Path::new(decoded).components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return true,
            Component::Normal(_) | Component::CurDir => {}
        }
    }

    false
}

/// Resolves a `trix://localhost/...` request against `project_root`.
///
/// Returns `(status_code, content_type, body)`.
pub fn serve_asset(project_root: &Path, uri: &str) -> (u16, &'static str, Vec<u8>) {
    let raw_path = extract_raw_path(uri);

    let stripped = if raw_path == "/" || raw_path.is_empty() {
        "index.html"
    } else if let Some(rest) = raw_path.strip_prefix('/') {
        rest
    } else {
        raw_path
    };

    let decoded = match percent_decode(stripped) {
        Ok(s) => s,
        Err(()) => {
            return (400, "text/plain; charset=utf-8", b"400 Bad Request".to_vec());
        }
    };

    let normalized = if decoded.is_empty() {
        "index.html"
    } else {
        decoded.as_str()
    };

    if is_unsafe_relative_path(normalized) {
        return (403, "text/plain; charset=utf-8", b"403 Forbidden".to_vec());
    }

    let canon_root = match fs::canonicalize(project_root) {
        Ok(root) => root,
        Err(_) => {
            return (404, "text/plain; charset=utf-8", b"404 Not Found".to_vec());
        }
    };

    let candidate = canon_root.join(normalized);

    let canon_candidate = match fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(_) => {
            return (404, "text/plain; charset=utf-8", b"404 Not Found".to_vec());
        }
    };

    if !canon_candidate.starts_with(&canon_root) {
        return (403, "text/plain; charset=utf-8", b"403 Forbidden".to_vec());
    }

    if canon_candidate.is_dir() {
        return (404, "text/plain; charset=utf-8", b"404 Not Found".to_vec());
    }

    match fs::read(&canon_candidate) {
        Ok(bytes) => (200, mime_type_for(&canon_candidate), bytes),
        Err(_) => (404, "text/plain; charset=utf-8", b"404 Not Found".to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_project() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "trix_desktop_proto_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("dist")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("index.html"), "<h1>Hi</h1>").unwrap();
        fs::write(root.join("dist/app.mjs"), "export const x = 1;").unwrap();
        fs::write(root.join("style.css"), "body { color: red; }").unwrap();
        fs::write(root.join("data.json"), "{\"ok\":true}").unwrap();
        fs::write(root.join("assets/my icon.png"), b"\x89PNG").unwrap();
        fs::write(root.join("assets/logo.svg"), "<svg></svg>").unwrap();
        root
    }

    #[test]
    fn serves_root_and_query_string() {
        let root = make_temp_project();
        let (status, mime, body) = serve_asset(&root, "trix://localhost/");
        assert_eq!(status, 200);
        assert_eq!(mime, "text/html; charset=utf-8");
        assert_eq!(body, b"<h1>Hi</h1>");

        let (status2, mime2, body2) =
            serve_asset(&root, "trix://localhost/index.html?v=1#top");
        assert_eq!(status2, 200);
        assert_eq!(mime2, "text/html; charset=utf-8");
        assert_eq!(body2, b"<h1>Hi</h1>");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn decodes_percent_encoding_and_sets_mime_types() {
        let root = make_temp_project();

        let (s, m, b) = serve_asset(&root, "trix://localhost/dist/app.mjs?t=123");
        assert_eq!((s, m), (200, "text/javascript; charset=utf-8"));
        assert_eq!(b, b"export const x = 1;");

        let (s, m, _) = serve_asset(&root, "trix://localhost/style.css");
        assert_eq!((s, m), (200, "text/css; charset=utf-8"));

        let (s, m, _) = serve_asset(&root, "trix://localhost/data.json");
        assert_eq!((s, m), (200, "application/json; charset=utf-8"));

        let (s, m, b) = serve_asset(&root, "trix://localhost/assets/my%20icon.png");
        assert_eq!((s, m), (200, "image/png"));
        assert_eq!(b, b"\x89PNG");

        let (s, m, _) = serve_asset(&root, "trix://localhost/assets/logo.svg");
        assert_eq!((s, m), (200, "image/svg+xml"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn returns_400_for_invalid_percent_encoding() {
        let root = make_temp_project();
        for uri in [
            "trix://localhost/%2",
            "trix://localhost/%ZZ",
            "trix://localhost/bad%2G.html",
            "trix://localhost/%FF",
        ] {
            let (status, _, _) = serve_asset(&root, uri);
            assert_eq!(status, 400, "expected 400 for {uri}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn blocks_path_traversal_and_escapes_with_403() {
        let root = make_temp_project();
        let outside = root.with_file_name(format!(
            "{}_outside.txt",
            root.file_name().unwrap().to_string_lossy()
        ));
        fs::write(&outside, "secret").unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("escape.txt")).unwrap();

        for uri in [
            "trix://localhost/../etc/passwd",
            "trix://localhost/dist/../../etc/passwd",
            "trix://localhost/%2e%2e/secret",
            "trix://localhost/assets\\secret.txt",
            "trix://localhost/assets%5csecret.txt",
            "trix://localhost/index.html%00.png",
            "trix://localhost//etc/passwd",
            "trix://localhost/%2fetc/passwd",
        ] {
            let (status, _, _) = serve_asset(&root, uri);
            assert_eq!(status, 403, "expected 403 for {uri}");
        }

        #[cfg(unix)]
        {
            let (status, _, _) = serve_asset(&root, "trix://localhost/escape.txt");
            assert_eq!(status, 403, "symlink outside project_root must return 403");
        }

        let _ = fs::remove_file(&outside);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn returns_404_for_missing_file_or_directory() {
        let root = make_temp_project();
        let (status, _, _) = serve_asset(&root, "trix://localhost/nope.html");
        assert_eq!(status, 404);

        let (status_dir, _, _) = serve_asset(&root, "trix://localhost/dist");
        assert_eq!(status_dir, 404);

        let _ = fs::remove_dir_all(&root);
    }
}
