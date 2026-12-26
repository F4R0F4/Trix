use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use trix::{codegen, loader, semantic, Target};
use trix_wasm::encoder::{SECTION_GLOBAL, SECTION_IMPORT, SECTION_MEMORY};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("trix_wasm_mem_test_{pid}_{n}_{label}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn parse_section_ids(bytes: &[u8]) -> Vec<u8> {
    let mut pos = 8;
    let mut ids = Vec::new();
    while pos < bytes.len() {
        ids.push(bytes[pos]);
        pos += 1;
        let mut len = 0u32;
        let mut shift = 0u32;
        loop {
            let b = bytes[pos];
            pos += 1;
            len |= ((b & 0x7F) as u32) << shift;
            if (b & 0x80) == 0 {
                break;
            }
            shift += 7;
        }
        pos += len as usize;
    }
    ids
}

fn compile_both(
    dir: &Path,
    entry_name: &str,
    target: Target,
    enable_sourcemap: bool,
) -> (
    PathBuf,
    PathBuf,
    Option<PathBuf>,
    Option<trix_wasm::WasmArtifact>,
) {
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

fn validate_wasm_in_both(wasm_path: &Path) {
    let script = format!(
        "import('node:fs').then(fs => {{ const b = fs.readFileSync({}); console.log(WebAssembly.validate(b)); }});",
        serde_json_quote(&wasm_path.to_string_lossy())
    );
    for rt in ["node", "bun"] {
        let out = Command::new(rt)
            .args(["-e", &script])
            .output()
            .expect("validate wasm");
        assert!(
            out.status.success(),
            "{rt} validate failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "true", "{rt}");
    }
}

fn all_wasm_fns(art: &trix_wasm::WasmArtifact) -> HashSet<&str> {
    art.functions
        .keys()
        .chain(art.fn_wrappers.keys())
        .map(String::as_str)
        .collect()
}

fn assert_memory_parity(dir: &Path, entry_name: &str, expected_fns: &[&str]) -> trix_wasm::WasmArtifact {
    let (js_path, wasm_mjs_path, wasm_path, artifact) =
        compile_both(dir, entry_name, Target::Node, false);
    let art = artifact.expect("expected WasmArtifact");
    let want: HashSet<&str> = expected_fns.iter().copied().collect();
    assert_eq!(all_wasm_fns(&art), want, "eligible Wasm functions mismatch");
    if let Some(wp) = &wasm_path {
        validate_wasm_in_both(wp);
    }

    let (js_code, js_out, js_err) = run_runtime("node", &js_path, false);
    assert_eq!(js_code, 0, "node JS failed: {js_err}");

    for rt in ["node", "bun"] {
        let (w_code, w_out, w_err) = run_runtime(rt, &wasm_mjs_path, false);
        assert_eq!(w_code, 0, "{rt} Wasm failed: {w_err}");
        assert_eq!(w_out, js_out, "{rt} Wasm output diverged from JS");
    }

    let (b_code, b_out, b_err) = run_runtime("bun", &js_path, false);
    assert_eq!(b_code, 0, "bun JS failed: {b_err}");
    assert_eq!(b_out, js_out);

    art
}

#[test]
fn m1_list_literals_index_push_grow_and_for_in_parity() {
    let dir = temp_dir("list_grow");
    let src = r#"
fn makeEmpty() -> list<num> (
  return []
)

fn makeSample() -> list<num> (
  return [10, -2.5, 3, 4.75, 0]
)

fn sumList(list<num>: xs) -> num (
  vars(num: s)
  for (x in xs) (
    attribute:s = s + x
  )
  return s
)

fn sumWithBreakContinue(list<num>: xs) -> num (
  vars(num: s)
  for (x in xs) (
    if x < 0 then continue end
    if x == 99 then break end
    attribute:s = s + x
  )
  return s
)

fn updateAndLen(list<num>: xs) -> num (
  vars(list<num>: a)
  attribute:a = xs
  attribute:a[0] = 42
  list:push(a, 100)
  return list:len(a)
)

fn pushMany(num: n) -> list<num> (
  vars(list<num>: xs)
  attribute:xs = []
  for (i in 0..n) (
    list:push(xs, i * 2 + 0.5)
  )
  return xs
)

fn pushFromEmptyParam(list<num>: xs, num: n) -> list<num> (
  vars(list<num>: a)
  attribute:a = xs
  for (i in 0..n) (
    list:push(a, i)
  )
  return a
)

fn pushDuringForIn(list<num>: xs) -> num (
  vars(
    list<num>: a
    num: s
  )
  attribute:a = xs
  for (x in a) (
    attribute:s = s + x
    if list:len(a) < 6 then
      list:push(a, x + 10)
    end
  )
  return s + list:len(a) * 1000
)

fn readWithNegZero(list<num>: xs) -> num (
  return xs[-0]
)

fn testU32Invalidation(list<num>: xs) -> num (
  vars(num: count)
  for (x in xs) (
    if x % 3 == 0 then
      attribute:count = count + 1
    end
  )
  return count
)

fn nestedForIn(list<num>: a, list<num>: b) -> num (
  vars(num: s)
  for (x in a) (
    for (y in b) (
      attribute:s = s + x * y
    )
  )
  return s
)

fn pureAdd(num: a, num: b) -> num (
  return a + b
)

main(
  vars(
    list<num>: e, s, big, empty2, mut, weird, grown
    num: r, len2
  )
  attribute:e = makeEmpty()
  attribute:s = makeSample()
  console:printLine('emptyLen=' (list:len(e)))
  console:printLine('sampleSum=' (sumList(s)) ',len=' (list:len(s)))
  console:printLine('bc=' (sumWithBreakContinue([1, -5, 2, 99, 1000])))
  console:printLine('negZeroIdx=' (readWithNegZero([77, 88])))

  attribute:mut = [1, 2, 3]
  attribute:len2 = updateAndLen(mut)
  console:printLine('mut=' (mut[0]) ',' (mut[1]) ',' (mut[2]) ',' (mut[3]) ',len=' len2)

  <> Grow far beyond 1 Wasm page (64 KiB): 15,000 f64s = 120,000 bytes!
  attribute:big = pushMany(15000)
  console:printLine('bigLen=' (list:len(big)) ',first=' (big[0]) ',mid=' (big[7500]) ',last=' (big[14999]) ',sum=' (sumList(big)))

  attribute:empty2 = []
  attribute:grown = pushFromEmptyParam(empty2, 50)
  console:printLine('emptyGrown=' (list:len(empty2)) ',' (empty2[49]) ',' (list:len(grown)) ',' (grown[0]))

  console:printLine('pushInFor=' (pushDuringForIn([1, 2])))
  attribute:weird = [-6, -3, 0, 1.5, 3, 6, 9, (0 / 0), (1 / 0), (-1 / 0)]
  console:printLine('u32Inv=' (testU32Invalidation(weird)))
  console:printLine('nested=' (nestedForIn([1, 2, 3], [10, 20])))
  console:printLine('pureAdd=' (pureAdd(3, 4)))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    let art = assert_memory_parity(
        &dir,
        "main.txr",
        &[
            "makeEmpty",
            "makeSample",
            "sumList",
            "sumWithBreakContinue",
            "updateAndLen",
            "pushMany",
            "pushFromEmptyParam",
            "pushDuringForIn",
            "readWithNegZero",
            "testU32Invalidation",
            "nestedForIn",
            "pureAdd",
        ],
    );
    assert!(art.needs_oob_import);
    assert!(art.bridge_preamble.is_some());
    // Pure scalar fn must remain directly in `functions` (not wrapped)!
    assert!(art.functions.contains_key("pureAdd"));
    assert!(!art.fn_wrappers.contains_key("pureAdd"));
    // List fns must be in `fn_wrappers`
    assert!(art.fn_wrappers.contains_key("pushMany"));
    assert!(art.fn_wrappers.contains_key("updateAndLen"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m2_scalar_structs_alignment_defaults_mutation_and_chaining() {
    let dir = temp_dir("structs");
    let src = r#"
struct Empty()

struct Mixed(
  bool: a
  num: b
  bool: c
  num: d
  bool: e
)

struct Vec2(
  num: x
  num: y
)

fn makeDefault() -> Mixed (
  return Mixed()
)

fn makePartial(num: v) -> Mixed (
  vars(Mixed: m)
  attribute:m = Mixed()
  attribute:m.b = v
  attribute:m.e = true
  return m
)

fn makeFull(bool: a, num: b, bool: c, num: d, bool: e) -> Mixed (
  return Mixed(e = e, d = d, c = c, b = b, a = a)
)

fn scoreMixed(Mixed: m) -> num (
  vars(num: s)
  attribute:s = m.b + m.d * 2
  if m.a then attribute:s = s + 100 end
  if m.c then attribute:s = s + 200 end
  if m.e then attribute:s = s + 400 end
  return s
)

fn flipAndBump(Mixed: m) -> Mixed (
  vars(Mixed: q)
  attribute:q = m
  attribute:q.a = not q.a
  attribute:q.b = q.b + 10.5
  attribute:q.c = true
  attribute:q.d = -q.d
  return q
)

fn addVec(Vec2: p, Vec2: q) -> Vec2 (
  return Vec2(x = p.x + q.x, y = p.y + q.y)
)

fn dotVec(Vec2: p, Vec2: q) -> num (
  return p.x * q.x + p.y * q.y
)

fn chainVec(num: n) -> Vec2 (
  vars(
    Vec2: acc, step
  )
  attribute:acc = Vec2()
  attribute:step = Vec2(x = 1.5, y = 2.5)
  for (i in 0..n) (
    attribute:acc = addVec(acc, step)
  )
  return acc
)

fn useEmpty(Empty: e) -> num (
  return 7
)

main(
  vars(
    Mixed: m1, m2, m3, m4
    Vec2: v1, v2, v3
    Empty: em
  )
  <> Dirty heap first to verify Struct() / partial Struct(...) never read stale bytes!
  attribute:m3 = makeFull(true, 999.5, true, -888.25, true)
  console:printLine('m3=' m3.a ',' m3.b ',' m3.c ',' m3.d ',' m3.e ',' (scoreMixed(m3)))

  attribute:m1 = makeDefault()
  console:printLine('m1=' m1.a ',' m1.b ',' m1.c ',' m1.d ',' m1.e ',' (scoreMixed(m1)))

  attribute:m2 = makePartial(12.25)
  console:printLine('m2=' m2.a ',' m2.b ',' m2.c ',' m2.d ',' m2.e ',' (scoreMixed(m2)))

  attribute:m4 = flipAndBump(m2)
  console:printLine('m2_after=' m2.a ',' m2.b ',' m2.c ',' m2.d ',' m2.e)
  console:printLine('m4=' m4.a ',' m4.b ',' m4.c ',' m4.d ',' m4.e)

  attribute:v1 = Vec2(x = 3, y = 4)
  attribute:v2 = Vec2(x = -1, y = 2)
  attribute:v3 = addVec(v1, v2)
  console:printLine('vec=' v3.x ',' v3.y ',dot=' (dotVec(v1, v2)))
  attribute:v3 = chainVec(100)
  console:printLine('chain=' v3.x ',' v3.y)

  attribute:em = Empty()
  console:printLine('empty=' (useEmpty(em)))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    let art = assert_memory_parity(
        &dir,
        "main.txr",
        &[
            "makeDefault",
            "makePartial",
            "makeFull",
            "scoreMixed",
            "flipAndBump",
            "addVec",
            "dotVec",
            "chainVec",
            "useEmpty",
        ],
    );
    let preamble = art.bridge_preamble.as_deref().unwrap();
    // Verify 8-byte aligned offsets in Mixed(bool a@0, num b@8, bool c@16, num d@24, bool e@32, size=40)
    assert!(preamble.contains("__trix_alloc(40)"), "Mixed size should be 40:\n{preamble}");
    assert!(preamble.contains("ptr + 0"), "a@0:\n{preamble}");
    assert!(preamble.contains("ptr + 8"), "b@8:\n{preamble}");
    assert!(preamble.contains("ptr + 16"), "c@16:\n{preamble}");
    assert!(preamble.contains("ptr + 24"), "d@24:\n{preamble}");
    assert!(preamble.contains("ptr + 32"), "e@32:\n{preamble}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m3_strict_oob_range_error_read_and_write_parity() {
    let dir = temp_dir("oob");
    let src = r#"
fn getAt(list<num>: xs, num: idx) -> num (
  return xs[idx]
)

fn setAt(list<num>: xs, num: idx, num: val) -> num (
  vars(list<num>: a)
  attribute:a = xs
  attribute:a[idx] = val
  return a[idx]
)

main(
  vars(
    list<num>: xs, empty
    num: inf, ninf, nanv, r
  )
  attribute:xs = [10, 20, 30]
  attribute:empty = []
  attribute:inf = 1 / 0
  attribute:ninf = -1 / 0
  attribute:nanv = 0 / 0

  try ( attribute:r = getAt(xs, -1) console:printLine('FAIL_R_NEG') ) catch (e) ( console:printLine('OK_R_NEG') )
  try ( attribute:r = getAt(xs, 3) console:printLine('FAIL_R_LEN') ) catch (e) ( console:printLine('OK_R_LEN') )
  try ( attribute:r = getAt(xs, 1.5) console:printLine('FAIL_R_FRAC') ) catch (e) ( console:printLine('OK_R_FRAC') )
  try ( attribute:r = getAt(xs, nanv) console:printLine('FAIL_R_NAN') ) catch (e) ( console:printLine('OK_R_NAN') )
  try ( attribute:r = getAt(xs, inf) console:printLine('FAIL_R_INF') ) catch (e) ( console:printLine('OK_R_INF') )
  try ( attribute:r = getAt(xs, ninf) console:printLine('FAIL_R_NINF') ) catch (e) ( console:printLine('OK_R_NINF') )
  try ( attribute:r = getAt(empty, 0) console:printLine('FAIL_R_EMPTY') ) catch (e) ( console:printLine('OK_R_EMPTY') )

  try ( attribute:r = setAt(xs, -1, 9) console:printLine('FAIL_W_NEG') ) catch (e) ( console:printLine('OK_W_NEG') )
  try ( attribute:r = setAt(xs, 3, 9) console:printLine('FAIL_W_LEN') ) catch (e) ( console:printLine('OK_W_LEN') )
  try ( attribute:r = setAt(xs, 1.5, 9) console:printLine('FAIL_W_FRAC') ) catch (e) ( console:printLine('OK_W_FRAC') )
  try ( attribute:r = setAt(xs, nanv, 9) console:printLine('FAIL_W_NAN') ) catch (e) ( console:printLine('OK_W_NAN') )
  try ( attribute:r = setAt(xs, inf, 9) console:printLine('FAIL_W_INF') ) catch (e) ( console:printLine('OK_W_INF') )
  try ( attribute:r = setAt(xs, ninf, 9) console:printLine('FAIL_W_NINF') ) catch (e) ( console:printLine('OK_W_NINF') )
  try ( attribute:r = setAt(empty, 0, 9) console:printLine('FAIL_W_EMPTY') ) catch (e) ( console:printLine('OK_W_EMPTY') )

  console:printLine('after=' (xs[0]) ',' (xs[1]) ',' (xs[2]))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    assert_memory_parity(&dir, "main.txr", &["getAt", "setAt"]);

    // Confirm the caught error is actually an instance of RangeError AND heap resets after trap
    let wasm_mjs = dir.join("out_wasm.mjs");
    let mut probe_code = fs::read_to_string(&wasm_mjs).unwrap();
    probe_code.push_str(
        r#"
let rangeErrors = 0;
for (const idx of [-1, 3, 1.5, NaN, Infinity, -Infinity]) {
  try { _fn_getAt([1, 2, 3], idx); } catch (e) { if (e instanceof RangeError) rangeErrors++; }
  try { _fn_setAt([1, 2, 3], idx, 9); } catch (e) { if (e instanceof RangeError) rangeErrors++; }
}
console.log('RANGE_ERRORS=' + rangeErrors + ',MEM=' + _wasmExports.memory.buffer.byteLength + ',DEPTH=' + _wasmDepth);
"#,
    );
    let probe_path = dir.join("probe_oob.mjs");
    fs::write(&probe_path, probe_code).unwrap();
    for rt in ["node", "bun"] {
        let (rc, out, err) = run_runtime(rt, &probe_path, false);
        assert_eq!(rc, 0, "{rt} probe_oob failed: {err}");
        assert!(
            out.contains("RANGE_ERRORS=12,MEM=65536,DEPTH=0"),
            "{rt} RangeError/heap-reset check failed:\n{out}"
        );
    }

    // Verify every single OK_* line was printed and zero FAIL_*
    let (_, w_out, _) = run_runtime("node", &wasm_mjs, false);
    assert!(!w_out.contains("FAIL_"), "unexpected pass on OOB:\n{w_out}");
    assert_eq!(w_out.matches("OK_").count(), 14, "output:\n{w_out}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m4_reentrancy_and_heap_reset_no_unbounded_growth() {
    let dir = temp_dir("reentrancy");
    let src = r#"
struct Pair(
  num: a
  num: b
)

fn recSum(num: n) -> num (
  vars(
    list<num>: xs
    Pair: p
  )
  if n <= 0 then return 0 end
  attribute:xs = [n, n * 2, n * 3]
  attribute:p = Pair(a = xs[0], b = xs[2])
  return p.a + p.b + recSum(n - 1)
)

fn allocAndSum(num: n) -> num (
  vars(
    list<num>: xs
    num: s
  )
  attribute:xs = []
  for (i in 0..n) (
    list:push(xs, i)
  )
  for (x in xs) (
    attribute:s = s + x
  )
  return s
)

main(
  vars(num: s, total)
  attribute:s = recSum(25)
  for (i in 0..500) (
    attribute:total = total + allocAndSum(200)
  )
  console:printLine('rec=' s ',total=' total)
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    assert_memory_parity(&dir, "main.txr", &["recSum", "allocAndSum"]);

    // Execute with memory size inspection appended to verify __heap_ptr resets every top-level call
    let wasm_mjs = dir.join("out_wasm.mjs");
    let mut code = fs::read_to_string(&wasm_mjs).unwrap();
    code.push_str("\nconsole.log('MEM_BYTES=' + _wasmExports.memory.buffer.byteLength);\n");
    let probe_path = dir.join("probe.mjs");
    fs::write(&probe_path, code).unwrap();

    for rt in ["node", "bun"] {
        let (rc, out, err) = run_runtime(rt, &probe_path, false);
        assert_eq!(rc, 0, "{rt} failed: {err}");
        // 500 calls * 200 f64s with growth > 1.5 MB if leaked; with reset must stay <= 65536 (1 page)!
        assert!(
            out.contains("MEM_BYTES=65536"),
            "{rt} heap leaked beyond 1 page:\n{out}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m5_fallback_non_scalar_types_and_transitive_js() {
    let dir = temp_dir("fallback");
    let src = r#"
struct Person(
  text: name
  num: age
)

struct Point(
  num: x
  num: y
)

fn pointLenSq(Point: p) -> num (
  return p.x * p.x + p.y * p.y
)

fn personAge(Person: p) -> num (
  return p.age
)

fn textListLen(list<text>: xs) -> num (
  return list:len(xs)
)

fn mapRead(map<text, num>: m) -> num (
  return map:len(m)
)

fn usesTry(list<num>: xs) -> num (
  try ( return xs[0] ) catch (e) ( return -1 )
)

fn callsFallback(list<num>: xs) -> num (
  return usesTry(xs) + 10
)

fn usesPop(list<num>: xs) -> num (
  vars(list<num>: a)
  attribute:a = xs
  return list:pop(a)
)

fn usesSlice(list<num>: xs) -> num (
  return list:len(list:slice(xs, 0, 1))
)

fn usesJson(num: x) -> text (
  return json:stringify(x)
)

fn usesConvert(text: s) -> num (
  return convert:toNum(s)
)

main(
  vars(
    Person: p
    Point: pt
    map<text, num>: m
  )
  attribute:p = Person(name = 'Ana', age = 30)
  attribute:pt = Point(x = 3, y = 4)
  attribute:m = map('a' = 1, 'b' = 2)
  console:printLine('pt=' (pointLenSq(pt)))
  console:printLine('age=' (personAge(p)))
  console:printLine('tlen=' (textListLen(['x', 'y'])))
  console:printLine('mlen=' (mapRead(m)))
  console:printLine('try=' (callsFallback([5])) ',' (callsFallback([])))
  console:printLine('pop=' (usesPop([7, 8])))
  console:printLine('slice=' (usesSlice([7, 8])))
  console:printLine('json=' (usesJson(42)))
  console:printLine('conv=' (usesConvert('12.5')))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    // Only `pointLenSq` should be compiled to Wasm; everything else falls back to JS cleanly.
    assert_memory_parity(&dir, "main.txr", &["pointLenSq"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m6_purely_scalar_module_with_unused_struct_has_no_memory_or_import_section() {
    let dir = temp_dir("scalar_minimal");
    let src = r#"
struct Unused(
  num: x
  bool: ok
)

fn add(num: a, num: b) -> num (
  return a + b
)

main(
  console:printLine(add(2, 3))
)
load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    let art = assert_memory_parity(&dir, "main.txr", &["add"]);
    assert!(!art.needs_oob_import);
    assert!(art.bridge_preamble.is_none());
    assert!(art.fn_wrappers.is_empty());
    let sections = parse_section_ids(&art.bytes);
    assert!(!sections.contains(&SECTION_IMPORT), "unexpected Import: {sections:?}");
    assert!(!sections.contains(&SECTION_MEMORY), "unexpected Memory: {sections:?}");
    assert!(!sections.contains(&SECTION_GLOBAL), "unexpected Global: {sections:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m7_web_target_standalone_base64_no_node_apis_and_exact_sourcemap() {
    let dir = temp_dir("web_target");
    let src = r#"
struct Box2(
  bool: active
  num: value
)

fn compute(list<num>: xs, Box2: b) -> num (
  vars(num: s)
  for (x in xs) (
    attribute:s = s + x
  )
  if b.active then
    return s + b.value
  end
  return s
)

fn boom(list<num>: xs) -> num (
  return xs[99]
)

main(
  console:printLine('val=' (compute([1, 2, 3], Box2(active = true, value = 10))))
)

crash(
  console:printLine(boom([1, 2]))
)

load:main()
"#;
    fs::write(dir.join("main.txr"), src).unwrap();

    let (_js_path, wasm_mjs_path, wasm_path, artifact) =
        compile_both(&dir, "main.txr", Target::Web, true);
    let art = artifact.expect("artifact");
    assert!(art.needs_oob_import);
    assert_eq!(all_wasm_fns(&art), HashSet::from(["compute", "boom"]));

    let code = fs::read_to_string(&wasm_mjs_path).unwrap();
    assert!(!code.contains("Buffer.from"), "must not emit Buffer.from in web target");
    assert!(!code.contains("node:"), "must not import node:* in web target");
    assert!(code.contains("export const load ="));
    assert!(code.contains("export { state,"));

    // Delete external .wasm file to prove standalone Base64 execution
    if let Some(wp) = wasm_path {
        fs::remove_file(wp).unwrap();
    }

    for rt in ["node", "bun"] {
        let (rc, out, err) = run_runtime(rt, &wasm_mjs_path, true);
        assert_eq!(rc, 0, "{rt} standalone web failed: {err}");
        assert_eq!(out.trim(), "val=16");
    }

    // Trigger `crash` via exported `load.crash()` and verify Node.js maps stack back to `main.txr`
    let runner = dir.join("run_crash.mjs");
    fs::write(
        &runner,
        format!(
            "import {{ load }} from {};\ntry {{ await load.crash(); }} catch (e) {{ console.log(e.name); console.log(e.stack); }}\n",
            serde_json_quote(&format!("./{}", wasm_mjs_path.file_name().unwrap().to_string_lossy()))
        ),
    )
    .unwrap();
    let (rc, out, err) = run_runtime("node", &runner, true);
    assert_eq!(rc, 0, "crash probe failed: {err}");
    assert!(out.contains("RangeError\nRangeError: List index out of bounds"), "expected RangeError:\n{out}");
    assert!(
        out.contains("main.txr:18:1") && out.contains("main.txr:27:3"),
        "expected source map to map stack trace back to exact lines in main.txr:\n{out}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m8_cli_trix_wasm_build_and_run_with_memory() {
    let dir = temp_dir("cli_mem");
    let txr = dir.join("app.txr");
    let out_mjs = dir.join("dist/app.mjs");
    fs::write(
        &txr,
        r#"
struct Acc(
  num: total
  bool: ok
)

fn runAcc(num: n) -> Acc (
  vars(
    list<num>: xs
    num: s
  )
  attribute:xs = []
  for (i in 0..n) (
    list:push(xs, i + 1)
  )
  for (x in xs) (
    attribute:s = s + x
  )
  return Acc(total = s, ok = s == 5050)
)

main(
  vars(Acc: a)
  attribute:a = runAcc(100)
  console:printLine(a.total ',' a.ok)
)
load:main()
"#,
    )
    .unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_trix-wasm"))
        .args(["run", txr.to_str().unwrap(), out_mjs.to_str().unwrap()])
        .output()
        .expect("run trix-wasm CLI");
    assert!(
        status.status.success(),
        "trix-wasm run failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&status.stdout).trim(), "5050,true");
    assert!(dir.join("dist/app.wasm").exists());
    assert!(dir.join("dist/app.mjs.map").exists());
    let _ = fs::remove_dir_all(&dir);
}
