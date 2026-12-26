use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Commands sent from the WebView (`window.trixDesktop`) to the native Rust host.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IpcCommand {
    SetTitle {
        title: String,
    },
    Close,
    #[serde(rename_all = "camelCase")]
    StorageSave {
        req_id: u64,
        key: String,
        value: String,
    },
    #[serde(rename_all = "camelCase")]
    StorageLoad {
        req_id: u64,
        key: String,
    },
}

/// Initialization script injecting `window.trixDesktop` with Promise-based storage IPC.
pub const INIT_SCRIPT: &str = r#"(() => {
  if (window.trixDesktop) return;

  const callbacks = Object.create(null);
  let nextReqId = 1;

  window.__trixDesktopCallbacks = callbacks;
  window.__trixDesktopResolve = function(reqId, ok, payload) {
    const entry = callbacks[reqId];
    if (!entry) return;
    delete callbacks[reqId];
    if (ok) {
      entry.resolve(payload);
    } else {
      entry.reject(new Error(String(payload)));
    }
  };

  function post(msg) {
    window.ipc.postMessage(JSON.stringify(msg));
  }

  function request(buildMsg) {
    return new Promise((resolve, reject) => {
      const reqId = nextReqId++;
      callbacks[reqId] = { resolve, reject };
      try {
        post(buildMsg(reqId));
      } catch (err) {
        delete callbacks[reqId];
        reject(err);
      }
    });
  }

  window.trixDesktop = Object.freeze({
    setTitle(title) {
      post({ type: "setTitle", title: String(title) });
    },
    close() {
      post({ type: "close" });
    },
    storageSave(key, value) {
      return request((reqId) => ({
        type: "storageSave",
        reqId,
        key: String(key),
        value: String(value),
      }));
    },
    storageLoad(key) {
      return request((reqId) => ({
        type: "storageLoad",
        reqId,
        key: String(key),
      }));
    },
  });
})();"#;

/// Parses a JSON IPC command received from `wry`'s `ipc_handler`.
pub fn parse_command(raw: &str) -> Result<IpcCommand, String> {
    serde_json::from_str(raw).map_err(|e| format!("Comando IPC inválido: {e}"))
}

/// Validates a storage key: non-empty, max 64 chars, only `[A-Za-z0-9_-]`.
pub fn sanitize_key(key: &str) -> Result<&str, String> {
    if key.is_empty() {
        return Err("Chave de armazenamento não pode ser vazia.".to_string());
    }
    if key.len() > 64 {
        return Err("Chave de armazenamento excede o limite de 64 caracteres.".to_string());
    }
    if !key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(
            "Chave de armazenamento inválida: use apenas letras, números, '_' e '-'.".to_string(),
        );
    }
    Ok(key)
}

/// Returns the default local data directory (`$XDG_DATA_HOME/trix-desktop` or `$HOME/.local/share/trix-desktop`).
pub fn default_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("trix-desktop");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join(".local")
                .join("share")
                .join("trix-desktop");
        }
    }
    PathBuf::from(".trix-desktop")
}

/// Saves a UTF-8 value under `dir/<sanitized_key>.dat`.
pub fn storage_save(dir: &Path, key: &str, value: &str) -> Result<(), String> {
    let safe_key = sanitize_key(key)?;
    fs::create_dir_all(dir)
        .map_err(|e| format!("Erro ao criar diretório de dados '{}': {e}", dir.display()))?;
    let path = dir.join(format!("{safe_key}.dat"));
    fs::write(&path, value)
        .map_err(|e| format!("Erro ao salvar chave '{safe_key}': {e}"))
}

/// Loads a UTF-8 value from `dir/<sanitized_key>.dat`, returning `Ok(None)` if absent.
pub fn storage_load(dir: &Path, key: &str) -> Result<Option<String>, String> {
    let safe_key = sanitize_key(key)?;
    let path = dir.join(format!("{safe_key}.dat"));
    match fs::read_to_string(&path) {
        Ok(content) => Ok(Some(content)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Erro ao ler chave '{safe_key}': {e}")),
    }
}

/// Builds a JS snippet that resolves or rejects a pending `window.trixDesktop` Promise.
///
/// Uses `serde_json::to_string` and escapes `<`, U+2028, and U+2029 for safe evaluation.
pub fn build_resolve_script(req_id: u64, ok: bool, payload: &Value) -> String {
    let json = serde_json::to_string(payload).unwrap_or_else(|_| "null".to_string());
    let escaped = json
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let ok_lit = if ok { "true" } else { "false" };
    format!("window.__trixDesktopResolve && window.__trixDesktopResolve({req_id}, {ok_lit}, {escaped});")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn parses_all_ipc_commands() {
        assert_eq!(
            parse_command(r#"{"type":"setTitle","title":"Olá"}"#).unwrap(),
            IpcCommand::SetTitle {
                title: "Olá".to_string()
            }
        );
        assert_eq!(parse_command(r#"{"type":"close"}"#).unwrap(), IpcCommand::Close);
        assert_eq!(
            parse_command(r#"{"type":"storageSave","reqId":7,"key":"user_1","value":"abc"}"#)
                .unwrap(),
            IpcCommand::StorageSave {
                req_id: 7,
                key: "user_1".to_string(),
                value: "abc".to_string(),
            }
        );
        assert_eq!(
            parse_command(r#"{"type":"storageLoad","reqId":8,"key":"theme-dark"}"#).unwrap(),
            IpcCommand::StorageLoad {
                req_id: 8,
                key: "theme-dark".to_string(),
            }
        );
        assert!(parse_command(r#"{"type":"unknown"}"#).is_err());
    }

    #[test]
    fn sanitizes_storage_keys() {
        assert_eq!(sanitize_key("theme"), Ok("theme"));
        assert_eq!(sanitize_key("User_Settings-01"), Ok("User_Settings-01"));
        assert_eq!(sanitize_key(&"a".repeat(64)).unwrap().len(), 64);

        for invalid in [
            "",
            "../x",
            "a/b",
            "a\\b",
            "key with space",
            "key.json",
            "café",
            "a\0b",
        ] {
            assert!(sanitize_key(invalid).is_err(), "should reject {invalid:?}");
        }
        assert!(sanitize_key(&"a".repeat(65)).is_err());
    }

    #[test]
    fn storage_roundtrip_and_missing_key() {
        let dir = unique_temp_dir("trix_desktop_storage");
        assert_eq!(storage_load(&dir, "missing").unwrap(), None);

        storage_save(&dir, "prefs_1", "linha 1\n\"café\" ☕").unwrap();
        assert_eq!(
            storage_load(&dir, "prefs_1").unwrap().as_deref(),
            Some("linha 1\n\"café\" ☕")
        );

        assert!(storage_save(&dir, "../escape", "nope").is_err());
        assert!(storage_load(&dir, "../escape").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_resolve_script_escapes_special_chars() {
        let payload = json!("a\"b\n</script>\u{2028}\u{2029}café");
        let script = build_resolve_script(42, true, &payload);
        assert!(script.contains("(42, true, "));
        assert!(script.contains(r#"\"b"#));
        assert!(script.contains(r#"\n"#));
        assert!(script.contains(r#"\u003c/script>"#));
        assert!(script.contains(r#"\u2028"#));
        assert!(script.contains(r#"\u2029"#));
        assert!(script.contains("café"));
        assert!(!script.contains("</script>"));

        let err_script = build_resolve_script(9, false, &json!("boom"));
        assert!(err_script.contains("(9, false, \"boom\")"));
    }
}
