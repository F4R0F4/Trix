use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use trix::{codegen, loader, semantic, Target};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("trix_wasm_test_{pid}_{n}_{label}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn compile_both(
    dir: &Path,
    entry_name: &str,
    target: Target,
    enable_sourcemap: bool,
) -> (PathBuf, PathBuf, Option<PathBuf>, Option<trix_wasm::WasmArtifact>) {
    let entry_path = dir.join(entry_name);
    let (program, source_map) =
        loader::load_program(entry_path.to_str().unwrap()).expect("load_program");
    let ctx = semantic::analyze_for_target(&program, target).expect("semantic analyze");

    let js_path = dir.join("out_js.mjs");
    let js_opts = codegen::javascript::CodegenOptions {
        source_map: enable_sourcemap,
        generated_file: Some("out_js.mjs".to_string()),
        output_dir: Some(dir.to_path_buf()),
        loader_source_map: Some(&source_map),
        ..Default::default()
    };
    let js_gen = codegen::javascript::generate_with_options(&program, &ctx, target, &js_opts);
    fs::write(&js_path, &js_gen.code).expect("write out_js.mjs");
    if let Some(map_json) = js_gen.source_map {
        fs::write(dir.join("out_js.mjs.map"), map_json).expect("write out_js.mjs.map");
    }

    let artifact = trix_wasm::compile_to_wasm(&program, &ctx).expect("compile_to_wasm");
    let (wasm_path, wasm_b64, wasm_fns, wasm_oob, wasm_preamble, wasm_wrappers) = match &artifact {
        Some(art) => {
            let wp = dir.join("out_wasm.wasm");
            fs::write(&wp, &art.bytes).expect("write out_wasm.wasm");
            let wrappers = if art.fn_wrappers.is_empty() {
                None
            } else {
                Some(art.fn_wrappers.clone())
            };
            (
                Some(wp),
                Some(art.base64.clone()),
                Some(art.functions.clone()),
                art.needs_oob_import,
                art.bridge_preamble.clone(),
                wrappers,
            )
        }
        None => (None, None, None, false, None, None),
    };

    let wasm_mjs_path = dir.join("out_wasm.mjs");
    let wasm_opts = codegen::javascript::CodegenOptions {
        source_map: enable_sourcemap,
        generated_file: Some("out_wasm.mjs".to_string()),
        output_dir: Some(dir.to_path_buf()),
        loader_source_map: Some(&source_map),
        wasm_bytes_base64: wasm_b64,
        wasm_functions: wasm_fns,
        wasm_needs_oob_import: wasm_oob,
        wasm_bridge_preamble: wasm_preamble,
        wasm_fn_wrappers: wasm_wrappers,
    };
    let wasm_gen = codegen::javascript::generate_with_options(&program, &ctx, target, &wasm_opts);
    fs::write(&wasm_mjs_path, &wasm_gen.code).expect("write out_wasm.mjs");
    if let Some(map_json) = wasm_gen.source_map {
        fs::write(dir.join("out_wasm.mjs.map"), map_json).expect("write out_wasm.mjs.map");
    }

    (js_path, wasm_mjs_path, wasm_path, artifact)
}

fn run_runtime(runtime: &str, mjs_path: &Path, enable_source_maps: bool) -> (i32, String, String) {
    let mut cmd = Command::new(runtime);
    if runtime == "node" && enable_source_maps {
        cmd.arg("--enable-source-maps");
    }
    let out = cmd.arg(mjs_path).output().expect("spawn JS runtime");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn run_eval(runtime: &str, script: &str) -> String {
    let out = Command::new(runtime)
        .args(["-e", script])
        .output()
        .expect("spawn JS runtime -e");
    assert!(
        out.status.success(),
        "{runtime} -e failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn assert_parity(dir: &Path, entry_name: &str, expected_wasm_fns: &[&str]) {
    let (js_path, wasm_mjs_path, wasm_path, artifact) =
        compile_both(dir, entry_name, Target::Node, false);

    let art = artifact.expect("expected WasmArtifact");
    let actual_fns: HashSet<&str> = art.functions.keys().map(String::as_str).collect();
    let want_fns: HashSet<&str> = expected_wasm_fns.iter().copied().collect();
    assert_eq!(actual_fns, want_fns, "eligible Wasm functions mismatch");

    // Validate Wasm binary in both Node.js and Bun
    if let Some(wp) = wasm_path {
        let validate_script = format!(
            "import('node:fs').then(fs => {{ const b = fs.readFileSync({}); console.log(WebAssembly.validate(b)); }});",
            serde_json_quote(&wp.to_string_lossy())
        );
        for rt in ["node", "bun"] {
            assert_eq!(run_eval(rt, &validate_script).trim(), "true", "{rt} validate");
        }
    }

    let (js_code, js_out, js_err) = run_runtime("node", &js_path, false);
    assert_eq!(js_code, 0, "node JS failed: {js_err}");

    for rt in ["node", "bun"] {
        let (w_code, w_out, w_err) = run_runtime(rt, &wasm_mjs_path, false);
        assert_eq!(w_code, 0, "{rt} Wasm failed: {w_err}");
        assert_eq!(w_out, js_out, "{rt} output diverged from JS");
    }

    // Also verify JS runtime parity on Bun
    let (b_js_code, b_js_out, b_js_err) = run_runtime("bun", &js_path, false);
    assert_eq!(b_js_code, 0, "bun JS failed: {b_js_err}");
    assert_eq!(b_js_out, js_out);
}

fn serde_json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[test]
fn t1_numeric_ieee754_and_math_parity() {
    let dir = temp_dir("ieee754");
    let src = r#"
fn negChain(num: x) -> num (
  return --(-x)
)

fn prec(num: a, num: b, num: c) -> num (
  return a + b * c - a / b + b % c
)

fn div(num: a, num: b) -> num (
  return a / b
)

fn rem(num: a, num: b) -> num (
  return a % b
)

fn eqNum(num: a, num: b) -> bool (
  return a == b
)

fn neNum(num: a, num: b) -> bool (
  return a != b
)

fn cmpAll(num: a, num: b) -> num (
  vars(num: s)
  if a < b then attribute:s = s + 1 end
  if a <= b then attribute:s = s + 2 end
  if a > b then attribute:s = s + 4 end
  if a >= b then attribute:s = s + 8 end
  if a == b then attribute:s = s + 16 end
  if a != b then attribute:s = s + 32 end
  return s
)

fn mathSqrt(num: x) -> num ( return math:sqrt(x) )
fn mathAbs(num: x) -> num ( return math:abs(x) )
fn mathFloor(num: x) -> num ( return math:floor(x) )
fn mathCeil(num: x) -> num ( return math:ceil(x) )
fn mathMin(num: a, num: b) -> num ( return math:min(a, b) )
fn mathMax(num: a, num: b) -> num ( return math:max(a, b) )

fn negZero() -> num (
  return -0
)

fn nestedRem(num: a, num: b, num: c, num: d) -> num (
  return (a % b) % (c % d)
)

main(
  vars(num: inf, ninf, nanv, nz)
  attribute:inf = 1 / 0
  attribute:ninf = -1 / 0
  attribute:nanv = 0 / 0
  attribute:nz = negZero()

  console:printLine('neg=' (negChain(5)) ',' (negChain(-3.5)))
  console:printLine('prec=' (prec(10, 4, 3)))
  console:printLine('div=' (div(1, 0)) ',' (div(-1, 0)) ',' (div(0, 0)))
  console:printLine('rem=' (rem(10, 3)) ',' (rem(-7, 2)) ',' (rem(7, -2)) ',' (rem(-7, -2)))
  console:printLine('rem_dec=' (rem(5.5, 2.1)) ',' (rem(10, 0)) ',' (rem(0, 0)))
  console:printLine('rem_inf=' (rem(10, inf)) ',' (rem(-10, ninf)) ',' (rem(inf, 3)) ',' (rem(inf, inf)) ',' (rem(nanv, 2)) ',' (rem(nz, 3)))
  console:printLine('nested_rem=' (nestedRem(100, 37, 17, 10)))
  console:printLine('nan_eq=' (eqNum(nanv, nanv)) ',' (neNum(nanv, nanv)))
  console:printLine('cmp=' (cmpAll(1, 2)) ',' (cmpAll(2, 2)) ',' (cmpAll(3, 2)) ',' (cmpAll(nanv, 1)) ',' (cmpAll(nanv, nanv)))
  console:printLine('sqrt=' (mathSqrt(9)) ',' (mathSqrt(-1)) ',' (mathSqrt(inf)))
  console:printLine('abs=' (mathAbs(-4.5)) ',' (mathAbs(0)) ',' (mathAbs(nanv)))
  console:printLine('floor=' (mathFloor(-1.2)) ',' (mathFloor(2.9)) ',' (mathFloor(nanv)))
  console:printLine('ceil=' (mathCeil(-1.2)) ',' (mathCeil(2.1)) ',' (mathCeil(nanv)))
  console:printLine('min=' (mathMin(3, 1)) ',' (mathMin(1, nanv)) ',' (mathMin(nanv, 1)))
  console:printLine('max=' (mathMax(3, 1)) ',' (mathMax(1, nanv)) ',' (mathMax(nanv, 1)))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    assert_parity(
        &dir,
        "main.txr",
        &[
            "negChain", "prec", "div", "rem", "eqNum", "neNum", "cmpAll", "mathSqrt", "mathAbs",
            "mathFloor", "mathCeil", "mathMin", "mathMax", "negZero", "nestedRem",
        ],
    );

    // Bit-exact Object.is verification (including -0 vs +0!) directly on Wasm exports
    let wasm_path = dir.join("out_wasm.wasm");
    let check_bits = format!(
        r#"
import('node:fs').then(fs => {{
  const bytes = fs.readFileSync({});
  const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));
  const e = inst.exports;
  const checks = [
    ['negZero', e.negZero(), -0],
    ['rem(10,3)', e.rem(10, 3), 10 % 3],
    ['rem(-7,2)', e.rem(-7, 2), -7 % 2],
    ['rem(7,-2)', e.rem(7, -2), 7 % -2],
    ['rem(-7,-2)', e.rem(-7, -2), -7 % -2],
    ['rem(5.5,2.1)', e.rem(5.5, 2.1), 5.5 % 2.1],
    ['rem(10,0)', e.rem(10, 0), 10 % 0],
    ['rem(0,0)', e.rem(0, 0), 0 % 0],
    ['rem(10,Inf)', e.rem(10, Infinity), 10 % Infinity],
    ['rem(-10,-Inf)', e.rem(-10, -Infinity), -10 % -Infinity],
    ['rem(Inf,3)', e.rem(Infinity, 3), Infinity % 3],
    ['rem(Inf,Inf)', e.rem(Infinity, Infinity), Infinity % Infinity],
    ['rem(NaN,2)', e.rem(NaN, 2), NaN % 2],
    ['rem(-0,3)', e.rem(-0, 3), (-0) % 3],
    ['rem(-0,-3)', e.rem(-0, -3), (-0) % (-3)],
    ['rem(0,-3)', e.rem(0, -3), 0 % (-3)],
    ['rem(-3,3)', e.rem(-3, 3), (-3) % 3],
    ['rem(3,-3)', e.rem(3, -3), 3 % (-3)],
    ['rem(-0,Inf)', e.rem(-0, Infinity), (-0) % Infinity],
    ['sqrt(-0)', e.mathSqrt(-0), Math.sqrt(-0)],
    ['sqrt(-1)', e.mathSqrt(-1), Math.sqrt(-1)],
    ['abs(-0)', e.mathAbs(-0), Math.abs(-0)],
    ['floor(-0)', e.mathFloor(-0), Math.floor(-0)],
    ['ceil(-0.5)', e.mathCeil(-0.5), Math.ceil(-0.5)],
    ['min(0,-0)', e.mathMin(0, -0), Math.min(0, -0)],
    ['min(-0,0)', e.mathMin(-0, 0), Math.min(-0, 0)],
    ['min(1,NaN)', e.mathMin(1, NaN), Math.min(1, NaN)],
    ['max(-0,0)', e.mathMax(-0, 0), Math.max(-0, 0)],
    ['max(0,-0)', e.mathMax(0, -0), Math.max(0, -0)],
    ['max(NaN,1)', e.mathMax(NaN, 1), Math.max(NaN, 1)],
    ['neg(0)', e.negChain(0), -0],
    ['neg(-0)', e.negChain(-0), 0],
    ['div(-0,1)', e.div(-0, 1), -0],
    ['div(1,-Inf)', e.div(1, -Infinity), -0],
  ];
  let failed = 0;
  for (const [name, got, want] of checks) {{
    if (!Object.is(got, want)) {{
      console.error(`FAIL ${{name}}: got=${{Object.is(got,-0)?'-0':got}} want=${{Object.is(want,-0)?'-0':want}}`);
      failed++;
    }}
  }}
  if (failed > 0) process.exit(1);
  console.log('ALL_BIT_EXACT=' + checks.length);
}});
"#,
        serde_json_quote(&wasm_path.to_string_lossy())
    );
    for rt in ["node", "bun"] {
        let out = run_eval(rt, &check_bits);
        assert!(out.contains("ALL_BIT_EXACT="), "{rt}: {out}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t2_control_flow_short_circuit_and_loops() {
    let dir = temp_dir("control_flow");
    let src = r#"
fn boom(num: x) -> bool (
  return boom(x + 1)
)

fn shortCircuitAnd(bool: flag) -> bool (
  return flag and boom(0)
)

fn shortCircuitOr(bool: flag) -> bool (
  return flag or boom(0)
)

fn logicOps(bool: a, bool: b) -> bool (
  return not not a and (not b or a == b)
)

fn deepIf(num: x) -> num (
  if x < 0 then
    if x < -10 then
      return -100
    else if x < -5 then
      return -50
    else
      return -1
    end
  else if x == 0 then
    return 0
  else
    if x > 10 then
      if x > 100 then
        return 1000
      end
      return 100
    end
    return 10
  end
)

fn distributedCond(num: a, num: b) -> bool (
  if a or b == 0 then
    return true
  end
  if a and b > 10 then
    return true
  end
  return false
)

fn nestedLoops(num: rows, num: cols) -> num (
  vars(num: total, r)
  attribute:r = 0
  while (r < rows) (
    attribute:r = r + 1
    if r == 2 then
      if rows > 3 then
        continue
      end
    end
    for (c in 0..cols) (
      if c % 2 == 0 then
        if c == 0 then
          continue
        end
      end
      if c == 5 then
        if r >= 3 then
          break
        end
      end
      attribute:total = total + r * 10 + c
    )
    if r == 6 then
      if total > 0 then
        break
      end
    end
  )
  return total
)

fn forEdgeCases() -> num (
  vars(num: acc, bound)
  attribute:bound = 5
  for (i in 10..5) (
    attribute:acc = acc + 999
  )
  for (i in -3..2) (
    if i == -1 then continue end
    attribute:acc = acc + i
  )
  for (i in 0..bound) (
    attribute:bound = 1
    if i == 3 then continue end
    attribute:acc = acc + 10
  )
  for (i in 0..3) (
    attribute:acc = acc + i
  )
  return acc
)

main(
  console:printLine('sc_and=' (shortCircuitAnd(false)))
  console:printLine('sc_or=' (shortCircuitOr(true)))
  console:printLine('logic=' (logicOps(true, false)) ',' (logicOps(false, false)) ',' (logicOps(true, true)))
  console:printLine('deep=' (deepIf(-20)) ',' (deepIf(-7)) ',' (deepIf(-2)) ',' (deepIf(0)) ',' (deepIf(5)) ',' (deepIf(50)) ',' (deepIf(200)))
  console:printLine('dist=' (distributedCond(0, 5)) ',' (distributedCond(1, 0)) ',' (distributedCond(15, 20)) ',' (distributedCond(5, 20)))
  console:printLine('loops=' (nestedLoops(8, 7)) ',' (nestedLoops(3, 7)))
  console:printLine('for_edges=' (forEdgeCases()))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    assert_parity(
        &dir,
        "main.txr",
        &[
            "boom",
            "shortCircuitAnd",
            "shortCircuitOr",
            "logicOps",
            "deepIf",
            "distributedCond",
            "nestedLoops",
            "forEdgeCases",
        ],
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t3_scope_recursion_reactive_let_and_transitive_fallback() {
    let dir = temp_dir("scope_fallback");
    let src = r#"
struct Point(
  num: x
  num: y
)

vars(
  num: counter, doubled, trixA, trixB, sumVal
  bool: isPos
)

fn answer() -> num (
  return 42
)

fn shadowGlobal(num: counter) -> num (
  vars(num: doubled)
  attribute:doubled = counter * 2
  return doubled + counter
)

fn fact(num: n) -> num (
  if n <= 1 then return 1 end
  return n * fact(n - 1)
)

fn isEven(num: n) -> bool (
  if n == 0 then return true end
  return isOdd(n - 1)
)

fn isOdd(num: n) -> bool (
  if n == 0 then return false end
  return isEven(n - 1)
)

fn positive(num: n) -> bool (
  return n > 0
)

fn leafText(num: x) -> num (
  vars(text: s)
  attribute:s = convert:toText(x)
  return text:len(s)
)

fn leafList(num: x) -> num (
  vars(list<num>: xs)
  attribute:xs = [x, x + 1]
  return list:len(xs)
)

fn leafMap(num: x) -> num (
  vars(map<text, num>: m)
  attribute:m = map('k' = x)
  return map:len(m)
)

fn leafStruct(num: x) -> num (
  vars(Point: p)
  attribute:p = Point(x = x, y = x)
  return p.x + p.y
)

fn leafTry(num: x) -> num (
  try (
    if x < 0 then throw 'neg' end
    return x
  ) catch (err) (
    return -1
  )
)

fn leafJson(num: x) -> num (
  vars(text: raw)
  attribute:raw = json:stringify(x)
  return text:len(raw)
)

fn leafConvert(num: x) -> num (
  if convert:toBool(x) then return 1 end
  return 0
)

fn leafRound(num: x) -> num (
  return math:round(x)
)

fn leafPow(num: x) -> num (
  return math:pow(x, 2)
)

fn midB(num: x) -> num (
  return leafText(x) + 1
)

fn topA(num: x) -> num (
  return midB(x) + 10
)

fn iterList(num: x) -> num (
  vars(
    list<num>: xs
    num: s
  )
  attribute:xs = [1, x]
  for (v in xs) (
    attribute:s = s + v
  )
  return s
)

main(
  let (fact(trixA) + shadowGlobal(trixB) = sumVal)
  let (answer() * 2 = doubled)
  let (positive(trixA) = isPos)

  attribute:counter = 999
  attribute:trixA = 5
  attribute:trixB = 10

  console:printLine('shadow=' (shadowGlobal(7)) ', global_counter=' counter)
  console:printLine('let=' sumVal ',' doubled ',' isPos)
  console:printLine('fact=' (fact(6)) ', even=' (isEven(10)) ',' (isEven(7)) ', odd=' (isOdd(9)))
  if positive(3) then
    console:printLine('bool_if=yes')
  end
  console:printLine('fallback=' (topA(123)) ',' (leafList(1)) ',' (leafMap(2)) ',' (leafStruct(3)) ',' (leafTry(-5)) ',' (leafJson(42)) ',' (leafConvert(1)) ',' (leafRound(2.6)) ',' (leafPow(4)) ',' (iterList(9)))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    // Only the pure scalar functions without transitive non-wasm callees should be in Wasm!
    assert_parity(
        &dir,
        "main.txr",
        &["answer", "shadowGlobal", "fact", "isEven", "isOdd", "positive"],
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t4_web_target_standalone_base64_and_sourcemaps() {
    let dir = temp_dir("web_sm");
    let web_src = r#"
fn addMul(num: a, num: b) -> num (
  return (a + b) * 2
)

fn isEven(num: n) -> bool (
  return n % 2 == 0
)

main(
  console:printLine('web=' (addMul(3, 4)) ',' (isEven(8)) ',' (isEven(7)))
)
load:main()
"#;
    fs::write(dir.join("web.txr"), web_src).unwrap();

    let (_js_path, wasm_mjs_path, wasm_path, artifact) =
        compile_both(&dir, "web.txr", Target::Web, true);
    assert!(artifact.is_some());

    let wasm_code = fs::read_to_string(&wasm_mjs_path).unwrap();
    assert!(!wasm_code.contains("node:"), "web bundle must not import node:*");
    assert!(
        !wasm_code.contains("Buffer.from"),
        "web bundle must not use Buffer.from"
    );
    assert!(wasm_code.contains("atob("), "web bundle must use atob");
    assert!(wasm_code.contains("Uint8Array.from"), "web bundle must use Uint8Array.from");
    assert!(
        wasm_code.contains("//# sourceMappingURL=out_wasm.mjs.map"),
        "sourcemap URL missing"
    );
    assert!(dir.join("out_wasm.mjs.map").is_file());

    // Delete external .wasm file to prove standalone Base64 execution
    if let Some(wp) = wasm_path {
        fs::remove_file(wp).unwrap();
    }
    for rt in ["node", "bun"] {
        let (code, out, err) = run_runtime(rt, &wasm_mjs_path, true);
        assert_eq!(code, 0, "{rt} standalone web failed: {err}");
        assert_eq!(out.trim(), "web=14,true,false");
    }

    // Also test --no-sourcemap with Wasm
    let (_js2, wasm2_mjs, _wp2, _art2) = compile_both(&dir, "web.txr", Target::Web, false);
    let code_no_sm = fs::read_to_string(&wasm2_mjs).unwrap();
    assert!(!code_no_sm.contains("sourceMappingURL="));

    // Source Map stack trace line precision: with and without --wasm
    let sm_dir = temp_dir("sm_trace");
    let sm_src = "fn calc(num: x) -> num (\n  return x * 2 + 1\n)\n\nfn failHere(num: x) -> num (\n  throw 'boom'\n)\n\nmain(\n  console:printLine('c=' (calc(5)))\n  console:printLine((failHere(1)))\n)\nload:main()\n";
    fs::write(sm_dir.join("boom.txr"), sm_src).unwrap();
    let (js_boom, wasm_boom, _, _) = compile_both(&sm_dir, "boom.txr", Target::Node, true);

    for (label, path) in [("js", &js_boom), ("wasm", &wasm_boom)] {
        let (code, _out, err) = run_runtime("node", path, true);
        assert_ne!(code, 0, "{label} should fail with thrown error");
        assert!(
            err.contains("boom.txr:6:"),
            "{label} stack trace did not map to boom.txr:6:\n{err}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&sm_dir);
}

#[test]
fn t5_multi_file_import_extern_dom_mock_and_reactive_let() {
    let dir = temp_dir("multi_file");

    fs::write(
        dir.join("math_lib.txr"),
        r#"
fn square(num: x) -> num (
  return x * x
)

fn isBig(num: x) -> bool (
  return x >= 25
)
"#,
    )
    .unwrap();

    fs::write(
        dir.join("ext_helper.mjs"),
        r#"
export function triple(n) { return n * 3; }
export async function asyncAdd(a, b) { return a + b; }
"#,
    )
    .unwrap();

    fs::write(
        dir.join("main.txr"),
        r#"
import './math_lib.txr'

extern './ext_helper.mjs' as helper (
  fn triple(num: n) -> num
  async fn asyncAdd(num: a, num: b) -> num
)

vars(
  num: base, sq, res
  bool: big
)

main(
  let (square(base) = sq)
  let (isBig(sq) = big)
  attribute:base = 5
  attribute:res = helper:triple(sq)
  attribute:res = helper:asyncAdd(res, 1)
  dom:setText('#out', 'ok')
  console:printLine('sq=' sq ', big=' big ', res=' res)
)
load:main()
"#,
    )
    .unwrap();

    let (js_path, wasm_mjs_path, _wp, art) = compile_both(&dir, "main.txr", Target::Web, true);
    let art = art.expect("expected Wasm artifact");
    assert!(art.functions.contains_key("square"));
    assert!(art.functions.contains_key("isBig"));

    // Run both with a minimal globalThis.document mock in Node and Bun
    let mock_js = r#"
const store = {};
globalThis.document = {
  head: { appendChild() {} },
  querySelector(sel) {
    return {
      set textContent(v) { store[sel] = v; console.log('DOM:' + sel + '=' + v); },
      get textContent() { return store[sel] ?? ''; },
      innerHTML: '',
      value: '',
      classList: { add() {}, remove() {} },
      remove() {},
    };
  },
  querySelectorAll() { return []; },
};
"#;
    let run_js_wrapper = dir.join("run_js.mjs");
    let run_wasm_wrapper = dir.join("run_wasm.mjs");
    fs::write(
        &run_js_wrapper,
        format!("{mock_js}\nawait import('./out_js.mjs');\n"),
    )
    .unwrap();
    fs::write(
        &run_wasm_wrapper,
        format!("{mock_js}\nawait import('./out_wasm.mjs');\n"),
    )
    .unwrap();

    let (jc, jo, je) = run_runtime("node", &run_js_wrapper, false);
    assert_eq!(jc, 0, "node JS failed: {je}");
    assert!(jo.contains("DOM:#out=ok"), "missing DOM mock output: {jo}");
    assert!(jo.contains("sq=25, big=true, res=76"), "unexpected JS output: {jo}");

    for rt in ["node", "bun"] {
        let (wc, wo, we) = run_runtime(rt, &run_wasm_wrapper, false);
        assert_eq!(wc, 0, "{rt} Wasm failed: {we}");
        assert_eq!(wo, jo, "{rt} Wasm diverged from JS");
    }

    let _ = fs::remove_file(js_path);
    let _ = fs::remove_file(wasm_mjs_path);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_cli_trix_wasm_build_and_run() {
    let dir = temp_dir("cli");
    fs::write(
        dir.join("app.txr"),
        "fn add(num: a, num: b) -> num (\n  return a + b\n)\nmain(\n  console:printLine('sum=' (add(19, 23)))\n)\nload:main()\n",
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_trix-wasm");
    let out_mjs = dir.join("bundle.mjs");
    let out_wasm = dir.join("bundle.wasm");
    let out_map = dir.join("bundle.mjs.map");

    let ver = Command::new(bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).starts_with("trix-wasm "));

    let build = Command::new(bin)
        .args([
            "build",
            dir.join("app.txr").to_str().unwrap(),
            out_mjs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    assert!(out_mjs.is_file());
    assert!(out_wasm.is_file());
    assert!(out_map.is_file());

    // Delete external .wasm and run standalone
    fs::remove_file(&out_wasm).unwrap();
    let (code, out, err) = run_runtime("node", &out_mjs, true);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.trim(), "sum=42");

    let run = Command::new(bin)
        .args([
            "run",
            dir.join("app.txr").to_str().unwrap(),
            dir.join("run_bundle.mjs").to_str().unwrap(),
            "--no-sourcemap",
        ])
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "sum=42");
    assert!(!dir.join("run_bundle.mjs.map").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t7_edge_cases_bool_eq_pipe_triple_loops_and_mutual_fallback() {
    let dir = temp_dir("edge_cases");
    let src = r#"
fn boolCmp(bool: a, bool: b) -> num (
  vars(num: s)
  if a == b then attribute:s = s + 1 end
  if a != b then attribute:s = s + 2 end
  if a or b == true then attribute:s = s + 4 end
  if a and b != false then attribute:s = s + 8 end
  return s
)

fn boomNum(num: x) -> num (
  return boomNum(x + 1)
)

fn distShortCircuit(num: a, num: b) -> bool (
  if a or b == 0 then
    return true
  end
  return false
)

fn distShortCircuitCall(num: a, num: b) -> bool (
  if a == 0 or b == boomNum(0) then
    return true
  end
  return false
)

fn pipeInLoop(num: n) -> num (
  vars(num: a, b, i)
  while (i < n) (
    attribute:i = i + 1 | attribute:a = a + i
    if i == 3 then attribute:b = b + 100 | continue end
    if i == 5 then attribute:b = b + 1000 | break end
    attribute:b = b + 1
  )
  return a + b
)

fn tripleNested(num: n) -> num (
  vars(num: sum, k)
  while (k < n) (
    attribute:k = k + 1
    for (i in 0..k) (
      vars(num: dummy)
      if i == 0 then
        if k > 1 then
          if n > 2 then
            continue
          end
        end
      end
      attribute:sum = sum + i + k
    )
  )
  return sum
)

fn mutBadA(num: n) -> num (
  if n <= 0 then return 0 end
  return mutBadB(n - 1) + 1
)

fn mutBadB(num: n) -> num (
  if n <= 0 then return math:round(0.4) end
  return mutBadA(n - 1) + 2
)

fn fastDouble(num: n) -> num (
  return n * 2
)

fn jsCallsWasm(num: n) -> num (
  vars(text: s)
  attribute:s = convert:toText(fastDouble(n))
  return text:len(s)
)

fn takeBool(bool: x) -> num (
  if x then return 10 end
  return 20
)

fn passBool(num: n) -> num (
  return takeBool(n > 5)
)

main(
  console:printLine('bool=' (boolCmp(true, true)) ',' (boolCmp(true, false)) ',' (boolCmp(false, false)))
  console:printLine('dist_sc=' (distShortCircuit(0, 5)) ',' (distShortCircuitCall(0, 0)))
  console:printLine('pipe=' (pipeInLoop(10)))
  console:printLine('mutbad=' (mutBadA(4)))
  console:printLine('jscall=' (jsCallsWasm(500)))
  console:printLine('passbool=' (passBool(3)) ',' (passBool(9)))
)
load:main()
"#;
    // Also test non-trivial triple nested without inner `vars` (Trix forbids `vars` inside `for`)
    let src = src.replace("      vars(num: dummy)\n", "");
    let src = src.replace(
        "  console:printLine('passbool=' (passBool(3)) ',' (passBool(9)))\n",
        "  console:printLine('passbool=' (passBool(3)) ',' (passBool(9)))\n  console:printLine('triple=' (tripleNested(5)))\n",
    );
    fs::write(dir.join("main.txr"), src).unwrap();

    assert_parity(
        &dir,
        "main.txr",
        &[
            "boolCmp",
            "boomNum",
            "distShortCircuit",
            "distShortCircuitCall",
            "pipeInLoop",
            "tripleNested",
            "fastDouble",
            "takeBool",
            "passBool",
        ],
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t8_zero_eligible_functions_emits_no_wasm() {
    let dir = temp_dir("no_wasm");
    fs::write(
        dir.join("text_only.txr"),
        "fn greet(text: name) -> text (\n  return text:upper(name)\n)\nmain(\n  console:printLine((greet('trix')))\n)\nload:main()\n",
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_trix-wasm");
    let out_mjs = dir.join("out.mjs");
    let out_wasm = dir.join("out.wasm");
    let status = Command::new(bin)
        .args([
            "build",
            dir.join("text_only.txr").to_str().unwrap(),
            out_mjs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
    assert!(out_mjs.is_file());
    assert!(!out_wasm.exists(), "should not emit .wasm when no fn is eligible");
    let code = fs::read_to_string(&out_mjs).unwrap();
    assert!(!code.contains("WebAssembly.instantiate"));
    assert!(!code.contains("atob("));

    let (rc, out, err) = run_runtime("node", &out_mjs, true);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out.trim(), "TRIX");

    let _ = fs::remove_dir_all(&dir);
}

fn read_uleb128(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        let byte = bytes[*pos];
        *pos += 1;
        result |= ((byte & 0x7F) as u32) << shift;
        if (byte & 0x80) == 0 {
            return result;
        }
        shift += 7;
    }
}

/// Extracts `(locals_and_body_bytes)` for each function in the Wasm Code section (id = 10).
fn extract_wasm_code_bodies(wasm: &[u8]) -> Vec<Vec<u8>> {
    assert_eq!(&wasm[..8], b"\0asm\x01\0\0\0");
    let mut pos = 8;
    while pos < wasm.len() {
        let section_id = wasm[pos];
        pos += 1;
        let section_len = read_uleb128(wasm, &mut pos) as usize;
        let end = pos + section_len;
        if section_id == 10 {
            let count = read_uleb128(wasm, &mut pos);
            let mut bodies = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let body_len = read_uleb128(wasm, &mut pos) as usize;
                let body_end = pos + body_len;
                // Skip local declarations vector so we only inspect instruction bytes
                let local_groups = read_uleb128(wasm, &mut pos);
                for _ in 0..local_groups {
                    let _cnt = read_uleb128(wasm, &mut pos);
                    pos += 1; // valtype
                }
                bodies.push(wasm[pos..body_end].to_vec());
                pos = body_end;
            }
            return bodies;
        }
        pos = end;
    }
    panic!("Code section not found in Wasm binary");
}

/// Checks if `bytes` contains `opcode` at an instruction boundary (simple scan skipping f64 immediates).
fn body_contains_opcode(body: &[u8], target: u8) -> bool {
    let mut i = 0;
    while i < body.len() {
        let op = body[i];
        i += 1;
        if op == target {
            return true;
        }
        match op {
            // f64.const <8-byte immediate>
            0x44 => i += 8,
            // i32.const / local.get / local.set / local.tee / br / br_if / call <LEB128>
            0x41 | 0x20 | 0x21 | 0x22 | 0x0C | 0x0D | 0x10 => {
                let _ = read_uleb128(body, &mut i);
            }
            // block / loop / if <blocktype>
            0x02..=0x04 => i += 1,
            _ => {}
        }
    }
    false
}

#[test]
fn t9_v182_mod_fast_paths_and_safe_const_folding() {
    let dir = temp_dir("v182_mod_opt");
    let src = r#"
fn modEqConst2(num: x) -> bool ( return x % 2 == 0 )
fn modNeConst2(num: x) -> bool ( return x % 2 != 0 )
fn modEqConst4(num: x) -> bool ( return x % 4 == 0 )
fn modEqConst8(num: x) -> bool ( return x % 8 == 0 )
fn modEqConst3(num: x) -> bool ( return x % 3 == 0 )
fn modNeConst7(num: x) -> bool ( return x % 7 != 0 )
fn modEqConstNeg2(num: x) -> bool ( return x % -2 == 0 )
fn modNeConstNeg3(num: x) -> bool ( return x % -3 != 0 )
fn modEqConstDec(num: x) -> bool ( return x % 2.5 == 0 )
fn modNeConstDec(num: x) -> bool ( return x % 2.5 != 0 )
fn symZeroMod(num: x) -> bool ( return 0 == x % 3 )
fn symZeroModNe(num: x) -> bool ( return 0 != x % 3 )

fn modEqDyn(num: a, num: b) -> bool ( return a % b == 0 )
fn modNeDyn(num: a, num: b) -> bool ( return a % b != 0 )

fn remConst2(num: x) -> num ( return x % 2 )
fn remConstNeg2(num: x) -> num ( return x % -2 )
fn remConstNeg3(num: x) -> num ( return x % -3 )
fn remConst4(num: x) -> num ( return x % 4 )
fn remConstDec(num: x) -> num ( return x % 2.5 )
fn remDyn(num: a, num: b) -> num ( return a % b )

fn countDiv3U32() -> num (
  vars(num: c)
  for (i in 0..1000) (
    if i % 3 == 0 then
      attribute:c = c + 1
    end
  )
  return c
)

fn sumModU32() -> num (
  vars(num: s)
  for (i in 0..100) (
    if i % 5 != 0 then
      attribute:s = s + (i % 7)
    end
  )
  return s
)

fn u32HighBounds() -> num (
  vars(num: s)
  for (i in 4294967290..4294967295) (
    attribute:s = s + (i % 4294967291)
  )
  return s
)

fn u32MutatedInIf(bool: flag) -> num (
  vars(num: x)
  attribute:x = 10
  if flag then
    attribute:x = -1.5
  end
  return x % 2
)

fn u32MutatedInWhile(num: limit) -> num (
  vars(num: x, k, acc)
  attribute:x = 10
  while (k < limit) (
    attribute:acc = acc + (x % 3)
    attribute:x = -2.5
    attribute:k = k + 1
  )
  return acc
)

fn isPrimeFor(num: n) -> bool (
  if n < 2 then return false end
  if n % 2 == 0 then return n == 2 end
  for (i in 3..n) (
    if i * i > n then break end
    if n % i == 0 then return false end
  )
  return true
)

fn isPrimeWhile(num: n) -> bool (
  vars(num: i)
  if n < 2 then return false end
  if n % 2 == 0 then return n == 2 end
  attribute:i = 3
  while (i * i <= n) (
    if n % i == 0 then return false end
    attribute:i = i + 2
  )
  return true
)

fn foldInf() -> num ( return 1 / 0 )
fn foldNegInf() -> num ( return -1 / 0 )
fn foldNaN() -> num ( return 0 / 0 )
fn foldModZero() -> num ( return 10 % 0 )
fn foldNegZero() -> num ( return -0 )
fn foldMulZero() -> num ( return -1 * 0 )
fn foldNegModZero() -> num ( return -6 % 3 )
fn foldOverflow() -> num (
  return 100000000000000000000000000000000000000000000000000000000000000000000000000000000 * 100000000000000000000000000000000000000000000000000000000000000000000000000000000 * 100000000000000000000000000000000000000000000000000000000000000000000000000000000 * 100000000000000000000000000000000000000000000000000000000000000000000000000000000
)
fn foldValid() -> num ( return (2 + 3 * 4) + (10 % 3) + (-7 % 2) + --5 )

fn checkConstModEdges() -> num (
  vars(num: s)
  if (-6 % 3) == 0 then attribute:s = s + 1 end
  if (5.0 % 2.5) == 0 then attribute:s = s + 2 end
  if (5.5 % 2.5) == 0 then attribute:s = s + 4 end
  if (-0 % 2) == 0 then attribute:s = s + 8 end
  if (10 % 0) == 0 then attribute:s = s + 16 end
  if (0 / 0 % 2) == 0 then attribute:s = s + 32 end
  if (0 / 0 % 2) != 0 then attribute:s = s + 64 end
  if (1 / 0 % 2) == 0 then attribute:s = s + 128 end
  if (0 % (1 / 0)) == 0 then attribute:s = s + 256 end
  if (-0 % (-1 / 0)) == 0 then attribute:s = s + 512 end
  return s
)

main(
  console:printLine('u32=' (countDiv3U32()) ',' (sumModU32()) ',' (u32HighBounds()))
  console:printLine('mut=' (u32MutatedInIf(true)) ',' (u32MutatedInIf(false)) ',' (u32MutatedInWhile(3)))
  console:printLine('pf=' (isPrimeFor(2)) ',' (isPrimeFor(97)) ',' (isPrimeFor(99)) ',' (isPrimeFor(2.5)) ',' (isPrimeFor(-5)))
  console:printLine('pw=' (isPrimeWhile(2)) ',' (isPrimeWhile(97)) ',' (isPrimeWhile(99)) ',' (isPrimeWhile(2.5)) ',' (isPrimeWhile(-5)))
  console:printLine('fold=' (foldInf()) ',' (foldNegInf()) ',' (foldNaN()) ',' (foldModZero()) ',' (foldOverflow()) ',' (foldValid()))
  console:printLine('edges=' (checkConstModEdges()))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    let expected_fns = [
        "modEqConst2",
        "modNeConst2",
        "modEqConst4",
        "modEqConst8",
        "modEqConst3",
        "modNeConst7",
        "modEqConstNeg2",
        "modNeConstNeg3",
        "modEqConstDec",
        "modNeConstDec",
        "symZeroMod",
        "symZeroModNe",
        "modEqDyn",
        "modNeDyn",
        "remConst2",
        "remConstNeg2",
        "remConstNeg3",
        "remConst4",
        "remConstDec",
        "remDyn",
        "countDiv3U32",
        "sumModU32",
        "u32HighBounds",
        "u32MutatedInIf",
        "u32MutatedInWhile",
        "isPrimeFor",
        "isPrimeWhile",
        "foldInf",
        "foldNegInf",
        "foldNaN",
        "foldModZero",
        "foldNegZero",
        "foldMulZero",
        "foldNegModZero",
        "foldOverflow",
        "foldValid",
        "checkConstModEdges",
    ];
    assert_parity(&dir, "main.txr", &expected_fns);

    // Bit-exact Object.is parity matrix directly against Wasm exports in Node.js and Bun
    let wasm_path = dir.join("out_wasm.wasm");
    let check_script = format!(
        r#"
import('node:fs').then(fs => {{
  const bytes = fs.readFileSync({});
  const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));
  const e = inst.exports;
  const checks = [
    // Constant == 0 / != 0 (pow2, odd, negative, decimal, symmetric)
    ['eq2(0)', Boolean(e.modEqConst2(0)), (0 % 2) === 0],
    ['eq2(-0)', Boolean(e.modEqConst2(-0)), ((-0) % 2) === 0],
    ['eq2(4)', Boolean(e.modEqConst2(4)), (4 % 2) === 0],
    ['eq2(5)', Boolean(e.modEqConst2(5)), (5 % 2) === 0],
    ['eq2(NaN)', Boolean(e.modEqConst2(NaN)), (NaN % 2) === 0],
    ['ne2(NaN)', Boolean(e.modNeConst2(NaN)), (NaN % 2) !== 0],
    ['eq2(Inf)', Boolean(e.modEqConst2(Infinity)), (Infinity % 2) === 0],
    ['ne2(Inf)', Boolean(e.modNeConst2(Infinity)), (Infinity % 2) !== 0],
    ['eq2(-Inf)', Boolean(e.modEqConst2(-Infinity)), ((-Infinity) % 2) === 0],
    ['eq4(8)', Boolean(e.modEqConst4(8)), (8 % 4) === 0],
    ['eq4(-8)', Boolean(e.modEqConst4(-8)), ((-8) % 4) === 0],
    ['eq4(6)', Boolean(e.modEqConst4(6)), (6 % 4) === 0],
    ['eq8(-16)', Boolean(e.modEqConst8(-16)), ((-16) % 8) === 0],
    ['eq3(-6)', Boolean(e.modEqConst3(-6)), ((-6) % 3) === 0],
    ['ne7(14)', Boolean(e.modNeConst7(14)), (14 % 7) !== 0],
    ['ne7(15)', Boolean(e.modNeConst7(15)), (15 % 7) !== 0],
    ['eqNeg2(-4)', Boolean(e.modEqConstNeg2(-4)), ((-4) % -2) === 0],
    ['eqNeg2(-0)', Boolean(e.modEqConstNeg2(-0)), ((-0) % -2) === 0],
    ['neNeg3(-6)', Boolean(e.modNeConstNeg3(-6)), ((-6) % -3) !== 0],
    ['neNeg3(5)', Boolean(e.modNeConstNeg3(5)), (5 % -3) !== 0],
    ['eqDec(5.0)', Boolean(e.modEqConstDec(5.0)), (5.0 % 2.5) === 0],
    ['eqDec(5.5)', Boolean(e.modEqConstDec(5.5)), (5.5 % 2.5) === 0],
    ['neDec(5.0)', Boolean(e.modNeConstDec(5.0)), (5.0 % 2.5) !== 0],
    ['neDec(5.5)', Boolean(e.modNeConstDec(5.5)), (5.5 % 2.5) !== 0],
    ['symEq(-6)', Boolean(e.symZeroMod(-6)), 0 === ((-6) % 3)],
    ['symNe(NaN)', Boolean(e.symZeroModNe(NaN)), 0 !== (NaN % 3)],

    // Dynamic == 0 / != 0 edge cases
    ['dynEq(0,Inf)', Boolean(e.modEqDyn(0, Infinity)), (0 % Infinity) === 0],
    ['dynNe(0,Inf)', Boolean(e.modNeDyn(0, Infinity)), (0 % Infinity) !== 0],
    ['dynEq(-0,-Inf)', Boolean(e.modEqDyn(-0, -Infinity)), ((-0) % (-Infinity)) === 0],
    ['dynNe(-0,-Inf)', Boolean(e.modNeDyn(-0, -Infinity)), ((-0) % (-Infinity)) !== 0],
    ['dynEq(-0,2)', Boolean(e.modEqDyn(-0, 2)), ((-0) % 2) === 0],
    ['dynEq(Inf,2)', Boolean(e.modEqDyn(Infinity, 2)), (Infinity % 2) === 0],
    ['dynNe(Inf,2)', Boolean(e.modNeDyn(Infinity, 2)), (Infinity % 2) !== 0],
    ['dynEq(10,0)', Boolean(e.modEqDyn(10, 0)), (10 % 0) === 0],
    ['dynNe(10,0)', Boolean(e.modNeDyn(10, 0)), (10 % 0) !== 0],
    ['dynEq(0,0)', Boolean(e.modEqDyn(0, 0)), (0 % 0) === 0],
    ['dynEq(NaN,2)', Boolean(e.modEqDyn(NaN, 2)), (NaN % 2) === 0],
    ['dynNe(NaN,2)', Boolean(e.modNeDyn(NaN, 2)), (NaN % 2) !== 0],
    ['dynEq(5.5,2.5)', Boolean(e.modEqDyn(5.5, 2.5)), (5.5 % 2.5) === 0],
    ['dynEq(5.0,2.5)', Boolean(e.modEqDyn(5.0, 2.5)), (5.0 % 2.5) === 0],
    ['dynEq(-6,3)', Boolean(e.modEqDyn(-6, 3)), ((-6) % 3) === 0],

    // Value remainder preserving -0 bit-exactly via Object.is
    ['remC2(-0)', e.remConst2(-0), (-0) % 2],
    ['remC2(-4)', e.remConst2(-4), (-4) % 2],
    ['remCNeg2(-0)', e.remConstNeg2(-0), (-0) % (-2)],
    ['remCNeg3(-6)', e.remConstNeg3(-6), (-6) % (-3)],
    ['remC4(-8)', e.remConst4(-8), (-8) % 4],
    ['remCDec(-5.0)', e.remConstDec(-5.0), (-5.0) % 2.5],
    ['remCDec(5.5)', e.remConstDec(5.5), 5.5 % 2.5],
    ['remDyn(-0,-Inf)', e.remDyn(-0, -Infinity), (-0) % (-Infinity)],
    ['remDyn(-6,3)', e.remDyn(-6, 3), (-6) % 3],
    ['remDyn(10,0)', e.remDyn(10, 0), 10 % 0],
    ['remDyn(Inf,3)', e.remDyn(Infinity, 3), Infinity % 3],

    // isPrime edge cases (dynamic parameter must NOT trap on float/neg/NaN and must match JS!)
    ['pf(2.5)', Boolean(e.isPrimeFor(2.5)), true],
    ['pf(-5)', Boolean(e.isPrimeFor(-5)), false],
    ['pf(NaN)', Boolean(e.isPrimeFor(NaN)), true],
    ['pf(97)', Boolean(e.isPrimeFor(97)), true],
    ['pf(99)', Boolean(e.isPrimeFor(99)), false],
    ['pw(2.5)', Boolean(e.isPrimeWhile(2.5)), true],
    ['pw(-5)', Boolean(e.isPrimeWhile(-5)), false],
    ['pw(NaN)', Boolean(e.isPrimeWhile(NaN)), true],
    ['pw(97)', Boolean(e.isPrimeWhile(97)), true],
    ['pw(99)', Boolean(e.isPrimeWhile(99)), false],

    // Safe constant folding preserving exact IEEE 754 bits
    ['foldInf', e.foldInf(), 1 / 0],
    ['foldNegInf', e.foldNegInf(), -1 / 0],
    ['foldNaN', e.foldNaN(), 0 / 0],
    ['foldModZero', e.foldModZero(), 10 % 0],
    ['foldNegZero', e.foldNegZero(), -0],
    ['foldMulZero', e.foldMulZero(), -1 * 0],
    ['foldNegModZero', e.foldNegModZero(), -6 % 3],
    ['foldOverflow', e.foldOverflow(), 1e308 * 10],
    ['foldValid', e.foldValid(), (2 + 3 * 4) + (10 % 3) + (-7 % 2) + 5],
    ['checkConstModEdges', e.checkConstModEdges(), 1 + 2 + 8 + 64 + 256 + 512],

    // u32 loops & sound invalidation
    ['countDiv3U32', e.countDiv3U32(), 334],
    ['u32HighBounds', e.u32HighBounds(), 4294967290 + 0 + 1 + 2 + 3],
    ['u32MutatedInIf(true)', e.u32MutatedInIf(1), (-1.5) % 2],
    ['u32MutatedInIf(false)', e.u32MutatedInIf(0), 10 % 2],
    ['u32MutatedInWhile', e.u32MutatedInWhile(3), (10 % 3) + ((-2.5) % 3) * 2],
  ];
  let failed = 0;
  for (const [name, got, want] of checks) {{
    if (!Object.is(got, want)) {{
      console.error(`FAIL ${{name}}: got=${{Object.is(got,-0)?'-0':got}} want=${{Object.is(want,-0)?'-0':want}}`);
      failed++;
    }}
  }}
  if (failed > 0) process.exit(1);
  console.log('ALL_V182_EXACT=' + checks.length);
}});
"#,
        serde_json_quote(&wasm_path.to_string_lossy())
    );
    for rt in ["node", "bun"] {
        let out = run_eval(rt, &check_script);
        assert!(out.contains("ALL_V182_EXACT="), "{rt}: {out}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t10_v182_wasm_bytecode_emits_expected_fast_paths() {
    let dir = temp_dir("v182_bytecode");
    let src = r#"
fn u32Loop(num: dummy) -> num (
  vars(num: c)
  for (i in 0..1000) (
    if i % 3 == 0 then
      attribute:c = c + 1
    end
  )
  return c + dummy
)

fn modParam(num: n, num: d) -> bool (
  return n % d == 0
)

fn modConstPow2(num: n) -> bool (
  return n % 4 == 0
)

fn modDynamicPrime(num: n) -> bool (
  if n < 2 then return false end
  if n % 2 == 0 then return n == 2 end
  for (i in 3..n) (
    if i * i > n then break end
    if n % i == 0 then return false end
  )
  return true
)

main(
  console:printLine((u32Loop(0)) ',' (modParam(10, 5)) ',' (modConstPow2(8)) ',' (modDynamicPrime(97)))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();
    let (_, _, _, artifact) = compile_both(&dir, "main.txr", Target::Node, false);
    let art = artifact.expect("expected WasmArtifact");
    let bodies = extract_wasm_code_bodies(&art.bytes);
    assert_eq!(bodies.len(), 4, "expected 4 Wasm function bodies");

    // Source order matches module function index order:
    // 0: u32Loop, 1: modParam, 2: modConstPow2, 3: modDynamicPrime
    const I32_REM_U: u8 = 0x70;
    const F64_DIV: u8 = 0xA3;
    const F64_COPYSIGN: u8 = 0xA6;

    assert!(
        body_contains_opcode(&bodies[0], I32_REM_U),
        "u32Loop must emit i32.rem_u (0x70)"
    );
    assert!(
        !body_contains_opcode(&bodies[1], I32_REM_U),
        "modParam must NOT emit i32.rem_u (0x70) for dynamic params"
    );
    assert!(
        !body_contains_opcode(&bodies[1], F64_COPYSIGN),
        "modParam (== 0) must NOT emit f64.copysign (0xA6)"
    );
    assert!(
        !body_contains_opcode(&bodies[2], F64_COPYSIGN),
        "modConstPow2 (== 0) must NOT emit f64.copysign (0xA6)"
    );
    assert!(
        !body_contains_opcode(&bodies[2], F64_DIV),
        "modConstPow2 (% 4 == 0) must use reciprocal mul instead of f64.div (0xA3)"
    );
    let recip_bits = (0.25_f64).to_le_bytes();
    assert!(
        bodies[2].windows(8).any(|w| w == recip_bits),
        "modConstPow2 (% 4 == 0) must embed exact reciprocal 0.25"
    );
    assert!(
        !body_contains_opcode(&bodies[3], I32_REM_U),
        "modDynamicPrime must NOT emit i32.rem_u (0x70) when n is a parameter"
    );

    let _ = fs::remove_dir_all(&dir);
}
