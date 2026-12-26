use std::fs;
use std::path::{Path, PathBuf};

/// Compiles a `.txr` entry file with `Target::Web` into `<project_root>/dist/<stem>.mjs`.
///
/// Returns `(project_root, output_path)` on success.
pub fn compile_entry_web(entry_path: &Path) -> Result<(PathBuf, PathBuf), String> {
    let raw_root = match entry_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let project_root = fs::canonicalize(&raw_root).unwrap_or(raw_root);

    let stem = entry_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Caminho de entrada inválido: '{}'", entry_path.display()))?;

    let output_path = project_root.join("dist").join(format!("{stem}.mjs"));
    compile_entry_web_to(entry_path, &output_path)?;
    Ok((project_root, output_path))
}

/// Compiles a `.txr` entry file with `Target::Web` directly to an explicit output path.
pub fn compile_entry_web_to(entry_path: &Path, output_path: &Path) -> Result<(), String> {
    let entry_str = entry_path.to_str().ok_or_else(|| {
        format!(
            "Caminho de entrada não é UTF-8 válido: '{}'",
            entry_path.display()
        )
    })?;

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

    let options = trix::codegen::javascript::CodegenOptions {
        source_map: true,
        generated_file: output_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string()),
        output_dir: output_path.parent().map(|p| p.to_path_buf()),
        loader_source_map: Some(&source_map),
        ..Default::default()
    };
    let generated = trix::codegen::javascript::generate_with_options(
        &program,
        &ctx,
        trix::Target::Web,
        &options,
    );

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("Erro ao criar diretório '{}': {e}", parent.display())
        })?;
    }

    fs::write(output_path, &generated.code).map_err(|e| {
        format!("Erro ao escrever '{}': {e}", output_path.display())
    })?;

    if let Some(map_json) = &generated.source_map {
        let mut map_os = output_path.as_os_str().to_os_string();
        map_os.push(".map");
        let map_path = PathBuf::from(map_os);
        fs::write(&map_path, map_json).map_err(|e| {
            format!("Erro ao escrever '{}': {e}", map_path.display())
        })?;
    }

    Ok(())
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
        std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn compiles_web_demo_without_node_imports() {
        let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/web_demo/app.txr");
        let tmp_dir = unique_temp_dir("trix_desktop_compile_test");
        let out_path = tmp_dir.join("dist").join("app.mjs");

        let res = compile_entry_web_to(&entry, &out_path);
        let content = res.and_then(|()| {
            fs::read_to_string(&out_path).map_err(|e| format!("read error: {e}"))
        });

        let _ = fs::remove_dir_all(&tmp_dir);

        let js = content.expect("web_demo should compile cleanly for Target::Web");
        assert!(!js.is_empty(), "generated JS bundle should not be empty");
        assert!(
            !js.contains("node:"),
            "web bundle must not contain node:* imports"
        );
    }

    #[test]
    fn reports_semantic_error_with_structured_diagnostic() {
        let tmp_dir = unique_temp_dir("trix_desktop_sem_err");
        fs::create_dir_all(&tmp_dir).unwrap();
        let entry = tmp_dir.join("bad.txr");
        let out = tmp_dir.join("dist").join("bad.mjs");
        fs::write(&entry, "vars(\n  num: x\n)\nmain(\n  attribute:x = 'texto'\n)\nload:main()\n").unwrap();

        let err = compile_entry_web_to(&entry, &out).unwrap_err();
        let _ = fs::remove_dir_all(&tmp_dir);

        assert!(err.contains("Erro semântico"), "got: {err}");
        assert!(err.contains("[E"), "expected error code in diagnostic, got: {err}");
    }

    #[test]
    fn rebases_relative_extern_specifiers_and_emits_source_map() {
        let tmp_dir = unique_temp_dir("trix_desktop_extern_rebase");
        fs::create_dir_all(&tmp_dir).unwrap();
        let entry = tmp_dir.join("app.txr");
        let out = tmp_dir.join("dist").join("app.mjs");
        let map = tmp_dir.join("dist").join("app.mjs.map");
        fs::write(
            &entry,
            "extern './helper.mjs' as helper (\n  fn ping() -> num\n)\nvars(\n  num: x\n)\nmain(\n  attribute:x = helper:ping()\n)\nload:main()\n",
        )
        .unwrap();

        let res = compile_entry_web_to(&entry, &out);
        let js = res.and_then(|()| {
            fs::read_to_string(&out).map_err(|e| format!("read js error: {e}"))
        });
        let map_exists = map.exists();
        let _ = fs::remove_dir_all(&tmp_dir);

        let js = js.expect("extern program should compile cleanly for Target::Web");
        assert!(
            js.contains("import * as _ext_helper from '../helper.mjs';"),
            "expected rebased extern import, got:\n{js}"
        );
        assert!(
            js.contains("//# sourceMappingURL=app.mjs.map"),
            "expected sourceMappingURL comment, got:\n{js}"
        );
        assert!(map_exists, "expected dist/app.mjs.map to be emitted");
    }
}
