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
pub fn desktop_entry_contents(icon_path: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Trix Desktop\nExec={APP_ID}\nIcon={}\nStartupWMClass={APP_ID}\nNoDisplay=true\n",
        icon_path.display()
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

/// Garante que o ícone PNG e o arquivo `.desktop` estejam atualizados dentro de `xdg_data_home`.
/// Retorna `Ok(true)` se algum arquivo foi criado ou atualizado.
pub fn ensure_linux_desktop_integration_in(xdg_data_home: &Path) -> Result<bool, String> {
    let mut changed = false;

    let icon_path = xdg_data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join(format!("{APP_ID}.png"));

    let needs_icon = fs::read(&icon_path).map(|b| b != ICON_PNG).unwrap_or(true);
    if needs_icon {
        if let Some(parent) = icon_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }
        fs::write(&icon_path, ICON_PNG)
            .map_err(|e| format!("Falha ao gravar ícone '{}': {e}", icon_path.display()))?;
        changed = true;
    }

    let desktop_path = xdg_data_home
        .join("applications")
        .join(format!("{APP_ID}.desktop"));
    let expected_desktop = desktop_entry_contents(&icon_path);

    let needs_desktop = fs::read_to_string(&desktop_path)
        .map(|s| s != expected_desktop)
        .unwrap_or(true);
    if needs_desktop {
        if let Some(parent) = desktop_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar '{}': {e}", parent.display()))?;
        }
        fs::write(&desktop_path, expected_desktop)
            .map_err(|e| format!("Falha ao gravar '{}': {e}", desktop_path.display()))?;
        changed = true;
    }

    Ok(changed)
}

/// No Linux, registra/atualiza automaticamente o ícone e o `.desktop` (idempotente)
/// e atualiza caches de ícones/desktop (GTK/KDE Plasma) quando houver mudança.
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration() {
    use std::process::{Command, Stdio};

    if let Some(data_home) = resolve_xdg_data_home() {
        match ensure_linux_desktop_integration_in(&data_home) {
            Ok(true) => {
                let apps_dir = data_home.join("applications");
                let hicolor_dir = data_home.join("icons").join("hicolor");
                let _ = Command::new("update-desktop-database")
                    .arg(&apps_dir)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = Command::new("gtk-update-icon-cache")
                    .args(["-f", "-t"])
                    .arg(&hicolor_dir)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = Command::new("kbuildsycoca6")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            Ok(false) => {}
            Err(err) => {
                eprintln!("trix-desktop: aviso ao registrar ícone Wayland: {err}");
            }
        }
    }
}

/// Define explicitamente `prgname`/`app_id` (Wayland) e `WM_CLASS` (X11) com identidade customizada.
#[cfg(target_os = "linux")]
pub fn set_linux_program_identity_for(app_id: &str, app_name: &str) {
    use std::ffi::CString;

    extern "C" {
        fn g_set_prgname(prgname: *const std::os::raw::c_char);
        fn g_set_application_name(application_name: *const std::os::raw::c_char);
    }
    if let (Ok(c_id), Ok(c_name)) = (CString::new(app_id), CString::new(app_name)) {
        unsafe {
            g_set_prgname(c_id.as_ptr());
            g_set_application_name(c_name.as_ptr());
        }
    }
}

/// Define explicitamente `prgname`/`app_id` (Wayland) e `WM_CLASS` (X11) como `"trix-desktop"`.
#[cfg(target_os = "linux")]
pub fn set_linux_program_identity() {
    set_linux_program_identity_for("trix-desktop", "Trix Desktop");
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
        let changed =
            ensure_linux_desktop_integration_in(&tmp).expect("first write should succeed");
        assert!(changed);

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
        assert!(desktop.contains("Exec=trix-desktop"));
        assert!(desktop.contains(&format!("Icon={}", icon_path.display())));
        assert!(desktop.contains("StartupWMClass=trix-desktop"));
        assert!(desktop.contains("NoDisplay=true"));

        // Segunda chamada deve ser idempotente e não alterar nada.
        let changed_again =
            ensure_linux_desktop_integration_in(&tmp).expect("second call should succeed");
        assert!(!changed_again);

        // Um .desktop legado (ex.: sem Exec= ou com Icon=trix-desktop relativo) é atualizado.
        fs::write(&desktop_path, "[Desktop Entry]\nIcon=trix-desktop\n").unwrap();
        let upgraded = ensure_linux_desktop_integration_in(&tmp).expect("upgrade should succeed");
        assert!(upgraded);
        assert!(fs::read_to_string(&desktop_path)
            .unwrap()
            .contains(&format!("Icon={}", icon_path.display())));

        let _ = fs::remove_dir_all(&tmp);
    }
}
