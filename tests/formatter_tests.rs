use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use trix::formatter::format_source;

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

struct TempPath {
    path: PathBuf,
    is_dir: bool,
}

impl TempPath {
    fn file(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("trix_v10_test_{}_{}", std::process::id(), name));
        Self { path, is_dir: false }
    }

    fn dir(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("trix_v10_test_dir_{}_{}", std::process::id(), name));
        let _ = fs::create_dir_all(&path);
        Self { path, is_dir: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        if self.is_dir {
            let _ = fs::remove_dir_all(&self.path);
        } else {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn assert_idempotent(src: &str) -> String {
    let first = format_source(src).expect("primeira formatação deve ter sucesso");
    let second = format_source(&first).expect("segunda formatação deve ter sucesso");
    assert_eq!(first, second, "format_source deve ser idempotente");
    first
}

#[test]
fn formats_examples_calc_and_v08_demo_idempotently() {
    let calc_src = fs::read_to_string(repo_root().join("examples/calc.txr"))
        .expect("deve ler examples/calc.txr");
    let calc_fmt = assert_idempotent(&calc_src);
    assert!(calc_fmt.contains("  if v1 or v2 == 0 then\n"));
    assert!(calc_fmt.contains("    attribute:hasError = true | console:printLine('Error: values cannot be 0.')\n"));
    assert!(calc_fmt.contains("  if hasError == true then kill:main()\n"));
    assert!(calc_fmt.ends_with('\n'));

    let v08_src = fs::read_to_string(repo_root().join("examples/v08_demo.txr"))
        .expect("deve ler examples/v08_demo.txr");
    let v08_fmt = assert_idempotent(&v08_src);
    assert!(v08_fmt.contains("<> Demo Trix v0.8 — Tratamento de Erros (try / catch / throw)\n"));
    assert!(v08_fmt.contains("  ) catch (err) (\n"));
    assert!(v08_fmt.contains("  <> (a) throw customizado em fn pura\n"));
    assert!(v08_fmt.ends_with('\n'));
}

#[test]
fn formats_try_catch_and_parameterized_blocks() {
    let messy = "\
greet(text: name)(
try (
console:printLine('hi ' name)
) catch (err) (
console:printLine('err: ' err)
)
)
";
    let expected = "\
greet(text: name)(
  try (
    console:printLine('hi ' name)
  ) catch (err) (
    console:printLine('err: ' err)
  )
)
";
    let got = assert_idempotent(messy);
    assert_eq!(got, expected);
}

#[test]
fn formats_inline_vs_multiline_if_and_preserves_comments() {
    let messy = "\
<> cabeçalho
main(
  vars(
    num:   x,y   <> vars inline
  )
  attribute:x = 1
  if x == 1 then console:printLine('inline <> literal') <> comentario inline
  if x > 0 then
  console:printLine('positivo')
  else
  <> ramo else
  console:printLine('nao positivo')
  end
)
";
    let expected = "\
<> cabeçalho
main(
  vars(
    num: x, y <> vars inline
  )
  attribute:x = 1
  if x == 1 then console:printLine('inline <> literal') <> comentario inline
  if x > 0 then
    console:printLine('positivo')
  else
    <> ramo else
    console:printLine('nao positivo')
  end
)
";
    let got = assert_idempotent(messy);
    assert_eq!(got, expected);
}

#[test]
fn cli_version_and_help_flags() {
    for flag in ["--version", "-V"] {
        let out = Command::new(trix_bin())
            .arg(flag)
            .output()
            .expect("deve executar trix --version");
        assert!(out.status.success(), "{flag} deve retornar exit 0");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains(env!("CARGO_PKG_VERSION")),
            "{flag} deve conter {}, obteve: {stdout}",
            env!("CARGO_PKG_VERSION")
        );
    }

    for flag in ["--help", "-h"] {
        let out = Command::new(trix_bin())
            .arg(flag)
            .output()
            .expect("deve executar trix --help");
        assert!(out.status.success(), "{flag} deve retornar exit 0");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for expected in ["build", "run", "dev", "check", "fmt", "--target=web", "--version", "--help"] {
            assert!(
                stdout.contains(expected),
                "{flag} deve mencionar '{expected}', obteve: {stdout}"
            );
        }
    }
}

#[test]
fn cli_check_ok_without_emitting_mjs_and_error_diagnostic() {
    let temp_cwd = TempPath::dir("check_cwd");
    let multi_main = repo_root().join("examples/v07_multi/main.txr");

    let ok_out = Command::new(trix_bin())
        .current_dir(temp_cwd.path())
        .arg("check")
        .arg(&multi_main)
        .output()
        .expect("deve executar trix check");
    assert!(
        ok_out.status.success(),
        "trix check em v07_multi/main.txr deve retornar 0, stderr: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert!(
        !temp_cwd.path().join("dist").exists(),
        "trix check não deve criar diretório dist/ ou arquivo .mjs"
    );

    let bad_file = TempPath::file("bad_check.txr");
    fs::write(
        bad_file.path(),
        "vars(\n  num: x\n)\n\nmain(\n  attribute:x = 'texto_invalido'\n)\n\nload:main()\n",
    )
    .expect("deve gravar arquivo inválido");

    let err_out = Command::new(trix_bin())
        .arg("check")
        .arg(bad_file.path())
        .output()
        .expect("deve executar trix check em arquivo com erro");
    assert_eq!(err_out.status.code(), Some(1), "trix check inválido deve retornar exit 1");
    let stderr = String::from_utf8_lossy(&err_out.stderr);
    let file_str = bad_file.path().to_string_lossy();
    assert!(
        stderr.contains(&format!("{file_str}:6:")),
        "stderr deve conter arquivo:linha:coluna, obteve:\n{stderr}"
    );
}

#[test]
fn cli_build_emits_mjs_at_temp_path() {
    let out_mjs = TempPath::file("build_out.mjs");
    let input = repo_root().join("examples/v07_multi/main.txr");

    let out = Command::new(trix_bin())
        .arg("build")
        .arg(&input)
        .arg(out_mjs.path())
        .output()
        .expect("deve executar trix build");
    assert!(
        out.status.success(),
        "trix build deve retornar 0, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_mjs.path().exists(), "trix build deve criar arquivo .mjs");
    let js = fs::read_to_string(out_mjs.path()).expect("deve ler .mjs gerado");
    assert!(js.contains("const state ="), "bundle .mjs deve conter state");
}

#[test]
fn cli_fmt_stdin_valid_and_invalid() {
    let mut child = Command::new(trix_bin())
        .args(["fmt", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("deve iniciar trix fmt --stdin");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"main(\nconsole:printLine('ok')\n)\n")
        .unwrap();
    let ok_out = child.wait_with_output().unwrap();
    assert!(ok_out.status.success(), "fmt --stdin válido deve retornar 0");
    assert_eq!(
        String::from_utf8_lossy(&ok_out.stdout),
        "main(\n  console:printLine('ok')\n)\n"
    );

    let mut bad_child = Command::new(trix_bin())
        .args(["fmt", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("deve iniciar trix fmt --stdin com erro");
    bad_child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"main(\n  attribute:x = \n")
        .unwrap();
    let bad_out = bad_child.wait_with_output().unwrap();
    assert_eq!(
        bad_out.status.code(),
        Some(1),
        "fmt --stdin com erro sintático deve retornar exit 1"
    );
    assert!(
        bad_out.stdout.is_empty(),
        "stdout deve estar VAZIO em erro de fmt --stdin, obteve: {:?}",
        String::from_utf8_lossy(&bad_out.stdout)
    );
    let stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        stderr.contains("Erro sintático"),
        "stderr deve conter erro sintático, obteve:\n{stderr}"
    );
}

#[test]
fn cli_fmt_check_and_in_place() {
    let temp_txr = TempPath::file("fmt_check.txr");
    fs::write(
        temp_txr.path(),
        "main(\nconsole:printLine('desformatado')\n)\n",
    )
    .expect("deve criar arquivo temporário");

    let check_before = Command::new(trix_bin())
        .args(["fmt", "--check"])
        .arg(temp_txr.path())
        .output()
        .expect("deve executar trix fmt --check");
    assert_eq!(
        check_before.status.code(),
        Some(1),
        "trix fmt --check deve retornar exit 1 em arquivo desformatado"
    );

    let fmt_in_place = Command::new(trix_bin())
        .arg("fmt")
        .arg(temp_txr.path())
        .output()
        .expect("deve executar trix fmt in-place");
    assert!(
        fmt_in_place.status.success(),
        "trix fmt in-place deve retornar exit 0"
    );

    let check_after = Command::new(trix_bin())
        .args(["fmt", "--check"])
        .arg(temp_txr.path())
        .output()
        .expect("deve executar trix fmt --check após formatar");
    assert!(
        check_after.status.success(),
        "trix fmt --check deve retornar exit 0 após formatação"
    );

    let content = fs::read_to_string(temp_txr.path()).unwrap();
    assert_eq!(content, "main(\n  console:printLine('desformatado')\n)\n");
}

#[test]
fn formats_else_if_chain_idempotently() {
    let messy = "\
main(
if option == 1 then
console:printLine('um')
else if option == 2 then
console:printLine('dois')
else if option == 3 then <> terceiro
console:printLine('tres')
else
console:printLine('outro')
end
)
";
    let expected = "\
main(
  if option == 1 then
    console:printLine('um')
  else if option == 2 then
    console:printLine('dois')
  else if option == 3 then <> terceiro
    console:printLine('tres')
  else
    console:printLine('outro')
  end
)
";
    let got = assert_idempotent(messy);
    assert_eq!(got, expected);
}
