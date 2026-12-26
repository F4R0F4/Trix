use std::fs;
use std::path::{Path, PathBuf};
use tao::window::Icon;

pub const APP_ID: &str = "trix-desktop";
pub const ICON_PNG: &[u8] = include_bytes!("../assets/trix-icon.png");
const ICON_RGBA_64: &[u8] = include_bytes!("../assets/trix-icon-64.rgba");
const ICON_DIM: u32 = 64;

/// Constrói o ícone nativo da janela a partir dos bytes RGBA embutidos no binário.
pub fn window_icon() -> Option<Icon> {
    Icon::from_rgba(ICON_RGBA_64.to_vec(), ICON_DIM, ICON_DIM).ok()
}

/// Conteúdo do arquivo `.desktop` usado pelo compositor Wayland/Linux para associar o ícone.
pub fn desktop_entry_contents() -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Trix Desktop\nIcon={APP_ID}\nStartupWMClass={APP_ID}\nNoDisplay=true\n"
    )
}

#[cfg(any(target_os = "linux", test))]
pub fn resolve_xdg_data_home() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
}

/// Garante que o ícone PNG e o arquivo `.desktop` existam dentro de `xdg_data_home`.
pub fn ensure_linux_desktop_integration_in(xdg_data_home: &Path) -> Result<(), String> {
    let icon_path = xdg_data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join(format!("{APP_ID}.png"));

    if !icon_path.exists() {
        if let Some(parent) = icon_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }
        fs::write(&icon_path, ICON_PNG)
            .map_err(|e| format!("Falha ao gravar ícone '{}': {e}", icon_path.display()))?;
    }

    let desktop_path = xdg_data_home
        .join("applications")
        .join(format!("{APP_ID}.desktop"));

    if !desktop_path.exists() {
        if let Some(parent) = desktop_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }
        fs::write(&desktop_path, desktop_entry_contents())
            .map_err(|e| format!("Falha ao gravar '{}': {e}", desktop_path.display()))?;
    }

    Ok(())
}

/// No Linux, registra automaticamente o ícone e o `.desktop` (idempotente).
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration() {
    if let Some(data_home) = resolve_xdg_data_home() {
        if let Err(err) = ensure_linux_desktop_integration_in(&data_home) {
            eprintln!("trix-desktop: aviso ao registrar ícone Wayland: {err}");
        }
    }
}

/// Define explicitamente `prgname`/`app_id` (Wayland) e `WM_CLASS` (X11) como `"trix-desktop"`.
#[cfg(target_os = "linux")]
pub fn set_linux_program_identity() {
    extern "C" {
        fn g_set_prgname(prgname: *const std::os::raw::c_char);
        fn g_set_application_name(application_name: *const std::os::raw::c_char);
    }
    unsafe {
        g_set_prgname(b"trix-desktop\0".as_ptr().cast());
        g_set_application_name(b"Trix Desktop\0".as_ptr().cast());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn window_icon_builds_from_embedded_rgba() {
        assert_eq!(&ICON_PNG[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(ICON_RGBA_64.len(), (ICON_DIM * ICON_DIM * 4) as usize);
        assert!(window_icon().is_some());
    }

    #[test]
    fn linux_desktop_integration_writes_icon_and_desktop_entry() {
        let tmp = make_temp_dir("trix_desktop_icon_test");
        ensure_linux_desktop_integration_in(&tmp).expect("first write should succeed");

        let icon_path = tmp
            .join("icons")
            .join("hicolor")
            .join("256x256")
            .join("apps")
            .join("trix-desktop.png");
        let desktop_path = tmp.join("applications").join("trix-desktop.desktop");

        assert_eq!(fs::read(&icon_path).unwrap(), ICON_PNG);

        let desktop = fs::read_to_string(&desktop_path).unwrap();
        assert!(desktop.contains("[Desktop Entry]"));
        assert!(desktop.contains("Type=Application"));
        assert!(desktop.contains("Name=Trix Desktop"));
        assert!(desktop.contains("Icon=trix-desktop"));
        assert!(desktop.contains("StartupWMClass=trix-desktop"));
        assert!(desktop.contains("NoDisplay=true"));

        // Segunda chamada deve ser idempotente e não sobrescrever arquivo existente.
        fs::write(&desktop_path, "custom").unwrap();
        ensure_linux_desktop_integration_in(&tmp).expect("second call should succeed");
        assert_eq!(fs::read_to_string(&desktop_path).unwrap(), "custom");

        let _ = fs::remove_dir_all(&tmp);
    }
}
