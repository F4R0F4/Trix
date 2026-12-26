use crate::icon;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MANIFEST_FILE: &str = "trix-app.json";
pub const DEFAULT_ENTRY_HTML: &str = "index.html";
pub const DEFAULT_WIDTH: f64 = 1024.0;
pub const DEFAULT_HEIGHT: f64 = 720.0;

const IGNORED_DIRS: &[&str] = &[".git", "target", "node_modules"];

fn default_entry_html() -> String {
    DEFAULT_ENTRY_HTML.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppManifest {
    pub name: String,
    pub title: String,
    pub width: f64,
    pub height: f64,
    #[serde(default = "default_entry_html")]
    pub entry: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageTarget {
    Dir,
    AppImage,
}

impl PackageTarget {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dir" => Ok(Self::Dir),
            "appimage" => Ok(Self::AppImage),
            other => Err(format!(
                "Alvo de empacotamento inválido '{other}'. Valores permitidos: dir, appimage."
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PackageConfig {
    pub entry: PathBuf,
    pub name: Option<String>,
    pub title: Option<String>,
    pub width: f64,
    pub height: f64,
    pub out_dir: Option<PathBuf>,
    pub target: PackageTarget,
}

struct CompiledWebBundle {
    stem: String,
    code: String,
    source_map: Option<String>,
}

fn slugify_non_empty(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut pending_dash = false;

    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
            pending_dash = false;
        } else if !out.is_empty() {
            pending_dash = true;
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Sanitizes an application name into a safe slug containing only `[a-z0-9-]`.
/// Falls back to `"trix-app"` if the input yields no usable characters.
#[cfg(test)]
pub fn sanitize_slug(raw: &str) -> String {
    slugify_non_empty(raw).unwrap_or_else(|| "trix-app".to_string())
}

/// Resolves the final slug from `--name`, falling back to the `.txr` file stem and then `"trix-app"`.
pub fn resolve_slug(name_override: Option<&str>, entry: &Path) -> String {
    name_override
        .and_then(slugify_non_empty)
        .or_else(|| {
            entry
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(slugify_non_empty)
        })
        .unwrap_or_else(|| "trix-app".to_string())
}

/// Loads and validates a `trix-app.json` manifest from disk.
pub fn load_manifest(path: &Path) -> Result<AppManifest, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Erro ao ler manifesto '{}': {e}", path.display()))?;
    let mut manifest: AppManifest = serde_json::from_str(&raw)
        .map_err(|e| format!("Manifesto '{}' inválido: {e}", path.display()))?;
    if !manifest.width.is_finite() || manifest.width <= 0.0 {
        return Err(format!(
            "Manifesto '{}': 'width' deve ser um número positivo.",
            path.display()
        ));
    }
    if !manifest.height.is_finite() || manifest.height <= 0.0 {
        return Err(format!(
            "Manifesto '{}': 'height' deve ser um número positivo.",
            path.display()
        ));
    }
    if manifest.entry.trim().is_empty() {
        manifest.entry = DEFAULT_ENTRY_HTML.to_string();
    }
    Ok(manifest)
}

fn compile_web_bundle(entry_path: &Path, project_root: &Path) -> Result<CompiledWebBundle, String> {
    let entry_str = entry_path.to_str().ok_or_else(|| {
        format!(
            "Caminho de entrada não é UTF-8 válido: '{}'",
            entry_path.display()
        )
    })?;

    let stem = entry_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Caminho de entrada inválido: '{}'", entry_path.display()))?
        .to_string();

    let (program, source_map) = trix::loader::load_program(entry_str).map_err(|e| e.message)?;

    let ctx = trix::semantic::analyze_for_target(&program, trix::Target::Web).map_err(|errs| {
        errs.into_iter()
            .map(|e| {
                source_map.format_structured_diagnostic(
                    "Erro semântico",
                    e.code,
                    e.span,
                    &e.message,
                    e.hint.as_deref(),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })?;

    // Compute relative `extern` specifiers and Source Map source paths against `<project_root>/dist`,
    // matching the relative tree copied into `resources/`, without modifying `project_root`.
    let options = trix::codegen::javascript::CodegenOptions {
        source_map: true,
        generated_file: Some(format!("{stem}.mjs")),
        output_dir: Some(project_root.join("dist")),
        loader_source_map: Some(&source_map),
        ..Default::default()
    };
    let generated = trix::codegen::javascript::generate_with_options(
        &program,
        &ctx,
        trix::Target::Web,
        &options,
    );

    Ok(CompiledWebBundle {
        stem,
        code: generated.code,
        source_map: generated.source_map,
    })
}

fn write_compiled_bundle(resources_dir: &Path, bundle: &CompiledWebBundle) -> Result<(), String> {
    let dist_dir = resources_dir.join("dist");
    fs::create_dir_all(&dist_dir)
        .map_err(|e| format!("Erro ao criar diretório '{}': {e}", dist_dir.display()))?;

    let js_path = dist_dir.join(format!("{}.mjs", bundle.stem));
    fs::write(&js_path, &bundle.code)
        .map_err(|e| format!("Erro ao escrever '{}': {e}", js_path.display()))?;

    if let Some(map_json) = &bundle.source_map {
        let map_path = dist_dir.join(format!("{}.mjs.map", bundle.stem));
        fs::write(&map_path, map_json)
            .map_err(|e| format!("Erro ao escrever '{}': {e}", map_path.display()))?;
    }

    Ok(())
}

fn is_ignored_dir_name(name: &str) -> bool {
    IGNORED_DIRS.contains(&name)
}

fn is_txr_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("txr"))
        .unwrap_or(false)
}

fn is_same_or_inside(candidate: &Path, excluded_dir: &Path) -> bool {
    candidate == excluded_dir || candidate.starts_with(excluded_dir)
}

fn copy_static_assets(src_dir: &Path, dst_dir: &Path, canon_out_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_dir)
        .map_err(|e| format!("Erro ao criar diretório '{}': {e}", dst_dir.display()))?;

    let entries = fs::read_dir(src_dir)
        .map_err(|e| format!("Erro ao ler diretório '{}': {e}", src_dir.display()))?;

    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Erro ao listar '{}': {e}", src_dir.display()))?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Erro ao inspecionar '{}': {e}", src_path.display()))?;

        if file_type.is_symlink() {
            continue;
        }

        if let Ok(canon) = fs::canonicalize(&src_path) {
            if is_same_or_inside(&canon, canon_out_dir) {
                continue;
            }
        }

        if file_type.is_dir() {
            if let Some(name_str) = file_name.to_str() {
                if is_ignored_dir_name(name_str) {
                    continue;
                }
            }
            copy_static_assets(&src_path, &dst_dir.join(&file_name), canon_out_dir)?;
        } else if file_type.is_file() {
            if is_txr_file(&src_path) {
                continue;
            }
            let dst_path = dst_dir.join(&file_name);
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "Erro ao copiar asset '{}' -> '{}': {e}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
        }
    }

    Ok(())
}

fn set_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| format!("Erro ao ler permissões de '{}': {e}", path.display()))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms)
            .map_err(|e| format!("Erro ao definir permissão 0755 em '{}': {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn clean_output_target(target_dir: &Path, canon_project_root: &Path) -> Result<(), String> {
    if target_dir.exists() {
        let canon_target = fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
        if canon_target == *canon_project_root || canon_project_root.starts_with(&canon_target) {
            return Err(format!(
                "Destino de empacotamento inválido '{}': conflita com o diretório do projeto.",
                target_dir.display()
            ));
        }
        fs::remove_dir_all(target_dir).map_err(|e| {
            format!(
                "Erro ao limpar diretório de saída '{}': {e}",
                target_dir.display()
            )
        })?;
    }
    Ok(())
}

fn write_file_with_parents(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Erro ao criar diretório '{}': {e}", parent.display()))?;
    }
    fs::write(path, contents)
        .map_err(|e| format!("Erro ao gravar '{}': {e}", path.display()))
}

fn copy_host_binary(exe_path: &Path, dst_path: &Path) -> Result<(), String> {
    if let Some(parent) = dst_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Erro ao criar diretório '{}': {e}", parent.display()))?;
    }
    fs::copy(exe_path, dst_path).map_err(|e| {
        format!(
            "Erro ao copiar executável '{}' -> '{}': {e}",
            exe_path.display(),
            dst_path.display()
        )
    })?;
    set_executable(dst_path)
}

fn executable_name(slug: &str) -> String {
    if cfg!(windows) {
        format!("{slug}.exe")
    } else {
        slug.to_string()
    }
}

fn sanitize_desktop_value(value: &str) -> String {
    value
        .chars()
        .filter(|&ch| ch != '\r' && ch != '\n')
        .collect::<String>()
        .trim()
        .to_string()
}

fn appimage_desktop_entry(slug: &str, title: &str) -> String {
    let safe_title = sanitize_desktop_value(title);
    let display_title = if safe_title.is_empty() {
        slug
    } else {
        safe_title.as_str()
    };
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name={display_title}\n\
Exec={slug}\n\
Icon={slug}\n\
Categories=Utility;\n\
StartupWMClass={slug}\n"
    )
}

fn apprun_script(slug: &str) -> String {
    format!(
        "#!/bin/sh\n\
HERE=\"$(dirname \"$0\")\"\n\
exec \"$HERE/usr/bin/{slug}\" --resources \"$HERE/usr/share/{slug}/resources\" \"$@\"\n"
    )
}

fn find_in_path(tool: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(tool);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn host_appimage_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "arm" => "armhf",
        "x86" => "i686",
        other => other,
    }
}

fn build_dir_bundle(
    project_root: &Path,
    canon_out_dir: &Path,
    out_dir: &Path,
    manifest: &AppManifest,
    manifest_json: &str,
    bundle: &CompiledWebBundle,
    exe_path: &Path,
) -> Result<PathBuf, String> {
    let bundle_dir = out_dir.join(&manifest.name);
    clean_output_target(&bundle_dir, project_root)?;

    let resources_dir = bundle_dir.join("resources");
    copy_static_assets(project_root, &resources_dir, canon_out_dir)?;
    write_compiled_bundle(&resources_dir, bundle)?;

    let bin_path = bundle_dir.join(executable_name(&manifest.name));
    copy_host_binary(exe_path, &bin_path)?;

    write_file_with_parents(&bundle_dir.join(MANIFEST_FILE), manifest_json.as_bytes())?;
    write_file_with_parents(&bundle_dir.join("trix-icon.png"), icon::ICON_PNG)?;

    Ok(bundle_dir)
}

fn build_appimage_dir(
    project_root: &Path,
    canon_out_dir: &Path,
    out_dir: &Path,
    manifest: &AppManifest,
    manifest_json: &str,
    bundle: &CompiledWebBundle,
    exe_path: &Path,
) -> Result<PathBuf, String> {
    let slug = &manifest.name;
    let appdir = out_dir.join(format!("{slug}.AppDir"));
    clean_output_target(&appdir, project_root)?;

    let share_app_dir = appdir.join("usr").join("share").join(slug);
    let resources_dir = share_app_dir.join("resources");
    copy_static_assets(project_root, &resources_dir, canon_out_dir)?;
    write_compiled_bundle(&resources_dir, bundle)?;

    write_file_with_parents(&share_app_dir.join(MANIFEST_FILE), manifest_json.as_bytes())?;

    let bin_path = appdir.join("usr").join("bin").join(slug);
    copy_host_binary(exe_path, &bin_path)?;

    let apprun_path = appdir.join("AppRun");
    write_file_with_parents(&apprun_path, apprun_script(slug).as_bytes())?;
    set_executable(&apprun_path)?;

    let desktop = appimage_desktop_entry(slug, &manifest.title);
    write_file_with_parents(&appdir.join(format!("{slug}.desktop")), desktop.as_bytes())?;
    write_file_with_parents(
        &appdir
            .join("usr")
            .join("share")
            .join("applications")
            .join(format!("{slug}.desktop")),
        desktop.as_bytes(),
    )?;

    write_file_with_parents(&appdir.join(format!("{slug}.png")), icon::ICON_PNG)?;
    write_file_with_parents(&appdir.join(".DirIcon"), icon::ICON_PNG)?;
    write_file_with_parents(
        &appdir
            .join("usr")
            .join("share")
            .join("icons")
            .join("hicolor")
            .join("256x256")
            .join("apps")
            .join(format!("{slug}.png")),
        icon::ICON_PNG,
    )?;

    Ok(appdir)
}

/// Packages a Trix web project into a distributable bundle (`dir` or Linux `appimage`).
pub fn run_package(config: &PackageConfig) -> Result<PathBuf, String> {
    if !config.width.is_finite() || config.width <= 0.0 {
        return Err(format!("--width deve ser um número positivo, recebido '{}'", config.width));
    }
    if !config.height.is_finite() || config.height <= 0.0 {
        return Err(format!("--height deve ser um número positivo, recebido '{}'", config.height));
    }
    if !config.entry.is_file() {
        return Err(format!(
            "Arquivo de entrada não encontrado: '{}'",
            config.entry.display()
        ));
    }

    let entry_path = fs::canonicalize(&config.entry).unwrap_or_else(|_| config.entry.clone());
    let raw_root = match entry_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let project_root = fs::canonicalize(&raw_root).unwrap_or(raw_root);

    let out_dir = config
        .out_dir
        .clone()
        .unwrap_or_else(|| project_root.join("bundle"));
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Erro ao criar diretório de saída '{}': {e}", out_dir.display()))?;
    let canon_out_dir = fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone());

    if canon_out_dir == project_root {
        return Err(format!(
            "O diretório --out ('{}') não pode ser igual ao diretório do projeto ('{}').",
            out_dir.display(),
            project_root.display()
        ));
    }

    // Compile before modifying output directories so failures leave no partial bundle.
    let bundle = compile_web_bundle(&entry_path, &project_root)?;

    let slug = resolve_slug(config.name.as_deref(), &entry_path);
    let title = config
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            config
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| bundle.stem.clone());

    let manifest = AppManifest {
        name: slug.clone(),
        title,
        width: config.width,
        height: config.height,
        entry: DEFAULT_ENTRY_HTML.to_string(),
    };
    let mut manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Erro ao serializar {MANIFEST_FILE}: {e}"))?;
    manifest_json.push('\n');

    let exe_path = std::env::current_exe()
        .map_err(|e| format!("Erro ao localizar executável atual: {e}"))?;

    match config.target {
        PackageTarget::Dir => build_dir_bundle(
            &project_root,
            &canon_out_dir,
            &out_dir,
            &manifest,
            &manifest_json,
            &bundle,
            &exe_path,
        ),
        PackageTarget::AppImage => {
            let appdir = build_appimage_dir(
                &project_root,
                &canon_out_dir,
                &out_dir,
                &manifest,
                &manifest_json,
                &bundle,
                &exe_path,
            )?;
            let appimage_path = out_dir.join(format!("{slug}.AppImage"));
            if let Some(tool) = find_in_path("appimagetool") {
                let arch = std::env::var("ARCH")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| host_appimage_arch().to_string());
                let status = Command::new(&tool)
                    .env("ARCH", &arch)
                    .arg(&appdir)
                    .arg(&appimage_path)
                    .status()
                    .map_err(|e| format!("Erro ao executar '{}': {e}", tool.display()))?;
                if !status.success() {
                    return Err(format!(
                        "appimagetool falhou com código {:?}. AppDir mantido em '{}'.",
                        status.code(),
                        appdir.display()
                    ));
                }
                Ok(appimage_path)
            } else {
                println!(
                    "appimagetool não encontrado no PATH; AppDir pronto em '{}'.",
                    appdir.display()
                );
                println!("Para gerar o .AppImage, execute:");
                println!(
                    "  appimagetool {} {}",
                    appdir.display(),
                    appimage_path.display()
                );
                Ok(appdir)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn create_sample_project(root: &Path, with_extern: bool) {
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(root.join("dist")).unwrap();

        fs::write(root.join("index.html"), "<html><body>Trix</body></html>").unwrap();
        fs::write(root.join("style.css"), "body { margin: 0; }").unwrap();
        fs::write(root.join("assets/logo.txt"), "asset").unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        fs::write(root.join("target/junk.bin"), "junk").unwrap();
        fs::write(root.join("node_modules/pkg/index.js"), "ignored").unwrap();
        fs::write(root.join("extra.txr"), "vars(\n  num: unused\n)\n").unwrap();
        fs::write(root.join("dist/app.mjs"), "// stale bundle").unwrap();

        if with_extern {
            fs::write(
                root.join("helper.mjs"),
                "export function ping() { return 42; }\n",
            )
            .unwrap();
            fs::write(
                root.join("app.txr"),
                "extern './helper.mjs' as helper (\n  fn ping() -> num\n)\nvars(\n  num: answer\n)\nmain(\n  attribute:answer = helper:ping()\n)\nload:main()\n",
            )
            .unwrap();
        } else {
            fs::write(
                root.join("app.txr"),
                "vars(\n  num: answer\n)\nmain(\n  attribute:answer = 7\n)\nload:main()\n",
            )
            .unwrap();
        }
    }

    fn assert_no_txr_under(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                assert_no_txr_under(&path);
            } else {
                assert!(
                    !is_txr_file(&path),
                    "unexpected .txr file copied into resources: {}",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn sanitizes_slug_names() {
        assert_eq!(sanitize_slug("My Cool App!"), "my-cool-app");
        assert_eq!(sanitize_slug("  --Hello___World--2026  "), "hello-world-2026");
        assert_eq!(sanitize_slug("Café App"), "caf-app");
        assert_eq!(sanitize_slug("!!!"), "trix-app");
        assert_eq!(sanitize_slug(""), "trix-app");

        assert_eq!(resolve_slug(Some("!!!"), Path::new("/x/my_demo.txr")), "my-demo");
        assert_eq!(resolve_slug(None, Path::new("/x/MyApp.txr")), "myapp");
        assert_eq!(resolve_slug(None, Path::new("/x/---.txr")), "trix-app");
    }

    #[test]
    fn target_dir_builds_portable_bundle_without_recursion_or_txr_leak() {
        let project = unique_temp_dir("trix_pkg_dir");
        create_sample_project(&project, false);

        // Place --out inside project_root to verify recursion protection.
        let out_dir = project.join("bundle");
        let cfg = PackageConfig {
            entry: project.join("app.txr"),
            name: Some("My Demo App!".to_string()),
            title: Some("Demo Window".to_string()),
            width: 800.0,
            height: 600.0,
            out_dir: Some(out_dir.clone()),
            target: PackageTarget::Dir,
        };

        let result_dir = run_package(&cfg).expect("dir packaging should succeed");
        assert_eq!(result_dir, out_dir.join("my-demo-app"));

        let bin = result_dir.join(executable_name("my-demo-app"));
        assert!(bin.is_file(), "binary should exist at {}", bin.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&bin).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "binary must be executable");
        }

        let manifest = load_manifest(&result_dir.join(MANIFEST_FILE)).unwrap();
        assert_eq!(manifest.name, "my-demo-app");
        assert_eq!(manifest.title, "Demo Window");
        assert_eq!(manifest.width, 800.0);
        assert_eq!(manifest.height, 600.0);
        assert_eq!(manifest.entry, "index.html");

        assert_eq!(fs::read(result_dir.join("trix-icon.png")).unwrap(), icon::ICON_PNG);

        let resources = result_dir.join("resources");
        assert!(resources.join("index.html").is_file());
        assert!(resources.join("style.css").is_file());
        assert!(resources.join("assets/logo.txt").is_file());
        assert!(resources.join("dist/app.mjs").is_file());
        assert!(resources.join("dist/app.mjs.map").is_file());

        let compiled_js = fs::read_to_string(resources.join("dist/app.mjs")).unwrap();
        assert!(
            !compiled_js.contains("// stale bundle"),
            "freshly compiled bundle must overwrite any stale project dist file"
        );
        assert!(!resources.join(".git").exists());
        assert!(!resources.join("target").exists());
        assert!(!resources.join("node_modules").exists());
        assert!(!resources.join("bundle").exists());
        assert_no_txr_under(&resources);

        // Ensure packaging did not mutate the original project's dist/app.mjs.
        assert_eq!(
            fs::read_to_string(project.join("dist/app.mjs")).unwrap(),
            "// stale bundle"
        );

        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn target_appimage_builds_valid_appdir_structure() {
        let project = unique_temp_dir("trix_pkg_appimage");
        create_sample_project(&project, false);
        let out_dir = unique_temp_dir("trix_pkg_appimage_out");
        let canon_project = fs::canonicalize(&project).unwrap();
        let canon_out = fs::canonicalize(&out_dir).unwrap();

        let bundle = compile_web_bundle(&project.join("app.txr"), &canon_project).unwrap();
        let manifest = AppManifest {
            name: "sample-app".to_string(),
            title: "Sample App".to_string(),
            width: 1024.0,
            height: 720.0,
            entry: "index.html".to_string(),
        };
        let manifest_json = serde_json::to_string_pretty(&manifest).unwrap();
        let exe_path = std::env::current_exe().unwrap();

        let appdir = build_appimage_dir(
            &canon_project,
            &canon_out,
            &canon_out,
            &manifest,
            &manifest_json,
            &bundle,
            &exe_path,
        )
        .expect("appdir build should succeed");

        let apprun = appdir.join("AppRun");
        assert!(apprun.is_file());
        let apprun_text = fs::read_to_string(&apprun).unwrap();
        assert!(apprun_text.starts_with("#!/bin/sh\n"));
        assert!(apprun_text.contains("usr/bin/sample-app"));
        assert!(apprun_text.contains("--resources"));
        assert!(apprun_text.contains("usr/share/sample-app/resources"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&apprun).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "AppRun must have mode 0755");
        }

        let root_desktop = appdir.join("sample-app.desktop");
        let share_desktop = appdir.join("usr/share/applications/sample-app.desktop");
        for desktop_path in [&root_desktop, &share_desktop] {
            let text = fs::read_to_string(desktop_path).unwrap();
            assert!(text.contains("[Desktop Entry]"));
            assert!(text.contains("Type=Application"));
            assert!(text.contains("Name=Sample App"));
            assert!(text.contains("Exec=sample-app"));
            assert!(text.contains("Icon=sample-app"));
            assert!(text.contains("Categories=Utility;"));
            assert!(text.contains("StartupWMClass=sample-app"));
        }

        assert_eq!(fs::read(appdir.join("sample-app.png")).unwrap(), icon::ICON_PNG);
        assert_eq!(fs::read(appdir.join(".DirIcon")).unwrap(), icon::ICON_PNG);
        assert_eq!(
            fs::read(appdir.join("usr/share/icons/hicolor/256x256/apps/sample-app.png")).unwrap(),
            icon::ICON_PNG
        );

        let usr_bin = appdir.join("usr/bin/sample-app");
        assert!(usr_bin.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&usr_bin).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "usr/bin binary must be executable");
        }

        let loaded_manifest = load_manifest(&appdir.join("usr/share/sample-app/trix-app.json")).unwrap();
        assert_eq!(loaded_manifest, manifest);

        let resources = appdir.join("usr/share/sample-app/resources");
        assert!(resources.join("index.html").is_file());
        assert!(resources.join("dist/app.mjs").is_file());
        assert!(!resources.join(".git").exists());
        assert_no_txr_under(&resources);

        let _ = fs::remove_dir_all(&project);
        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn rewrites_relative_extern_and_copies_extern_js_into_resources() {
        let project = unique_temp_dir("trix_pkg_extern");
        create_sample_project(&project, true);
        let out_dir = project.join("dist-bundle");

        let cfg = PackageConfig {
            entry: project.join("app.txr"),
            name: Some("extern-app".to_string()),
            title: None,
            width: 1024.0,
            height: 720.0,
            out_dir: Some(out_dir),
            target: PackageTarget::Dir,
        };

        let bundle_dir = run_package(&cfg).expect("extern packaging should succeed");
        let resources = bundle_dir.join("resources");
        let js = fs::read_to_string(resources.join("dist/app.mjs")).unwrap();
        assert!(
            js.contains("import * as _ext_helper from '../helper.mjs';"),
            "expected relative extern import in packaged bundle, got:\n{js}"
        );
        assert!(
            resources.join("helper.mjs").is_file(),
            "expected helper.mjs to be copied into resources/"
        );
        assert_no_txr_under(&resources);

        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn rejects_out_dir_equal_to_project_root() {
        let project = unique_temp_dir("trix_pkg_same_out");
        create_sample_project(&project, false);
        let cfg = PackageConfig {
            entry: project.join("app.txr"),
            name: None,
            title: None,
            width: 1024.0,
            height: 720.0,
            out_dir: Some(project.clone()),
            target: PackageTarget::Dir,
        };

        let err = run_package(&cfg).unwrap_err();
        assert!(err.contains("--out"), "got: {err}");

        let _ = fs::remove_dir_all(&project);
    }
}
