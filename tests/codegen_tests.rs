use trix::codegen::javascript;
use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::semantic;

fn compile(src: &str) -> String {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    let ctx = semantic::analyze(&program).expect("semantic ok");
    javascript::generate(&program, &ctx)
}

#[test]
fn generates_expected_js_for_calc_example() {
    let js = compile(include_str!("../examples/calc.txr"));
    assert!(js.contains("const _console = {"));
    assert!(js.contains("const state = {"));
    assert!(js.contains("get result() { return (state.v1 / state.v2); }"));
    assert!(js.contains("const _active = new Map();"));
    assert!(js.contains("async function _block_main()"));
    assert!(js.contains("if (_active.has(\"main\")) return;"));
    assert!(js.contains("if ((state.v1 === 0) || (state.v2 === 0))"));
    assert!(js.contains("_active.get(\"main\")?.abort(); _active.delete(\"main\"); return;"));
    assert!(js.contains("`Result of ${state.v1} / ${state.v2} = ${state.result}`"));
    assert!(js.contains("`You pressed: ${state.key}`"));
    assert!(js.contains("_rl.resume();"));
    assert!(js.contains("await _entry();"));
}

#[test]
fn generates_unary_pipe_and_chained_getters() {
    let src = r#"
vars(
  num: v1, v2, result, doubled
)
helper(
  console:printLine('ok')
)
main(
  let (v1 / v2 = result)
  let (result * 2 = doubled)
  attribute:v1 = -10
  load:helper() | kill:main()
)
load:main()
"#;
    let js = compile(src);
    assert!(js.contains("state.v1 = (-10);"));
    assert!(js.contains("get result() { return (state.v1 / state.v2); }"));
    assert!(js.contains("get doubled() { return (state.result * 2); }"));
    assert!(js.contains(
        "await _block_helper();\n    if (_ctrl.signal.aborted) return;\n    _active.get(\"main\")?.abort(); _active.delete(\"main\"); return;"
    ));
}

#[test]
fn escapes_template_and_double_quoted_strings() {
    let src = r#"
vars(
  text: msg
)
main(
  attribute:msg = 'line1\n\t\'quoted\' \\end'
  console:printLine('val: ' msg)
)
"#;
    let js = compile(src);
    assert!(js.contains("state.msg = \"line1\\n\\t'quoted' \\\\end\";"));
    assert!(js.contains("await _console.printLine(`val: ${state.msg}`);"));
}

#[test]
fn generates_not_and_mod_expressions() {
    let src = r#"
vars(
  num: a, b, r
  bool: flag, x, y
)
main(
  attribute:x = not flag
  attribute:y = not not flag
  attribute:r = a % b
)
"#;
    let js = compile(src);
    assert!(js.contains("state.x = (!state.flag);"));
    assert!(js.contains("state.y = (!(!state.flag));"));
    assert!(js.contains("state.r = (state.a % state.b);"));
}

#[test]
fn generates_while_for_break_continue() {
    let src = r#"
vars(
  num: n, acc
)
main(
  while (n < 5) (
    attribute:n = n + 1
    if n == 2 then continue
    if n == 4 then break
  )
  for (i in 0..3) (
    attribute:acc = acc + i
  )
)
"#;
    let js = compile(src);
    assert!(js.contains("while ((state.n < 5)) {"));
    assert!(js.contains("continue;"));
    assert!(js.contains("break;"));
    assert!(js.contains("const _end_0 = 3;"));
    assert!(js.contains("for (let _local_i = 0; _local_i < _end_0; _local_i++) {"));
    assert!(js.contains("state.acc = (state.acc + _local_i);"));
}

#[test]
fn generates_block_params_local_vars_and_load_args() {
    let src = r#"
vars(
  num: total
)
greet(text: name, num: times)(
  vars(
    num: count
  )
  attribute:count = count + times
  attribute:total = total + count
  console:printLine(name ': ' count)
)
main(
  load:greet('Arthur', 3)
)
load:main()
"#;
    let js = compile(src);
    assert!(js.contains("async function _block_greet(_local_name, _local_times) {"));
    assert!(js.contains("let _local_count = 0;"));
    assert!(js.contains("_local_count = (_local_count + _local_times);"));
    assert!(js.contains("state.total = (state.total + _local_count);"));
    assert!(js.contains("await _block_greet(\"Arthur\", 3);"));
}

#[test]
fn generates_sync_pure_fn_and_let_call() {
    let src = r#"
fn answer() -> num (
  return 42
)

fn add(num: a, num: b) -> num (
  return a + b
)

vars(
  num: v1, v2, sum, ans
)

main(
  let (add(v1, v2) = sum)
  attribute:ans = answer()
  console:printLine('sum=' sum ', ans=' ans)
)

load:main()
"#;
    let js = compile(src);
    assert!(js.contains("function _fn_answer() {"));
    assert!(js.contains("function _fn_add(_local_a, _local_b) {"));
    assert!(!js.contains("async function _fn_"));
    assert!(js.contains("return (_local_a + _local_b);"));
    assert!(js.contains("get sum() { return _fn_add(state.v1, state.v2); }"));
    assert!(js.contains("state.ans = _fn_answer();"));
}

#[test]
fn generates_abort_controller_for_kill() {
    let src = r#"
vars(
  text: line
)

stopper(
  kill:worker()
)

worker(
  while (true) (
    attribute:line = console:read('Prompt: ')
    load:stopper()
  )
)

load:worker()
"#;
    let js = compile(src);
    assert!(js.contains("const _active = new Map();"));
    assert!(js.contains("const _ctrl = new AbortController();"));
    assert!(js.contains("_active.set(\"worker\", _ctrl);"));
    assert!(js.contains("if (_active.get(\"worker\") === _ctrl) _active.delete(\"worker\");"));
    assert!(js.contains("_active.get(\"worker\")?.abort(); _active.delete(\"worker\");"));
    assert!(js.contains("if (_ctrl.signal.aborted) return;"));
    assert!(js.contains("_console.read(\"Prompt: \", _ctrl.signal)"));
}

#[test]
fn generates_abort_check_after_async_if_condition() {
    let src = r#"
main(
  if console:readBool('Continuar? ') then
    console:printLine('ok')
  end
)
load:main()
"#;
    let js = compile(src);
    assert!(js.contains("const _cond_0 = (await _console.readBool(\"Continuar? \", _ctrl.signal));"));
    assert!(js.contains("if (_ctrl.signal.aborted) return;"));
    assert!(js.contains("if (_cond_0) {"));
}

#[test]
fn generates_list_runtime_operations_and_for_in_without_await() {
    let src = r#"
vars(
  list<num>: scores, extra, merged, sub
  num: first, count, popped
)

main(
  attribute:scores = [10, 20, 30]
  attribute:first = scores[0]
  attribute:scores[0] = 99
  attribute:count = list:len(scores)
  list:push(scores, 40)
  attribute:popped = list:pop(scores)
  attribute:extra = [50, 60]
  attribute:merged = list:concat(scores, extra)
  attribute:sub = list:slice(merged, 0, 2)
  list:clear(extra)
  for (s in scores) (
    console:printLine(s)
  )
)

load:main()
"#;
    let js = compile(src);
    assert!(js.contains("const _list = {"));
    assert!(js.contains("scores: [],"));
    assert!(js.contains("state.scores = [10, 20, 30];"));
    assert!(js.contains("state.first = _list.get(state.scores, 0);"));
    assert!(js.contains("_list.set(state.scores, 0, 99);"));
    assert!(js.contains("state.count = _list.len(state.scores);"));
    assert!(js.contains("_list.push(state.scores, 40);"));
    assert!(js.contains("state.popped = _list.pop(state.scores);"));
    assert!(js.contains("state.merged = _list.concat(state.scores, state.extra);"));
    assert!(js.contains("state.sub = _list.slice(state.merged, 0, 2);"));
    assert!(js.contains("_list.clear(state.extra);"));
    assert!(!js.contains("await _list."));
    assert!(js.contains("for (const _local_s of state.scores) {"));
}

#[test]
fn generates_struct_factory_literal_field_access_and_path_assignment() {
    let src = r#"
struct User(
  text: name
  num: age
)

vars(
  User: u, empty
  list<User>: users
  text: who
)

main(
  attribute:u = User(name = 'Ana', age = 25)
  attribute:empty = User()
  attribute:who = u.name
  attribute:u.age = 18
  attribute:users = [u]
  attribute:users[0].age = 18
)

load:main()
"#;
    let js = compile(src);
    assert!(js.contains("function _default_User() {"));
    assert!(js.contains("return { name: \"\", age: 0 };"));
    assert!(js.contains("u: _default_User(),"));
    assert!(js.contains("state.u = ({ name: \"Ana\", age: 25 });"));
    assert!(js.contains("state.empty = _default_User();"));
    assert!(js.contains("state.who = state.u.name;"));
    assert!(js.contains("state.u.age = 18;"));
    assert!(js.contains("_list.get(state.users, 0).age = 18;"));
}

#[test]
fn generates_v06_stdlib_sync_and_async_file_calls() {
    let src = r#"
struct Config(
  text: name
  num: version
  list<text>: tags
)

vars(
  Config: cfg, loaded
  text: raw, up, content
  num: p
  bool: ok
)

main(
  attribute:p = math:pow(2, 3)
  attribute:up = text:upper('trix')
  attribute:cfg = Config(name = up, version = p, tags = ['core'])
  list:push(cfg.tags, 'v06')
  attribute:raw = json:stringify(cfg)
  file:write('/tmp/trix_cg.json', raw)
  attribute:ok = file:exists('/tmp/trix_cg.json')
  attribute:content = file:read('/tmp/trix_cg.json')
  attribute:loaded = json:parse(content)
)

load:main()
"#;
    let js = compile(src);
    assert!(!js.contains("const _math = {"));
    assert!(js.contains("const _text = {"));
    assert!(js.contains("const _json = {"));
    assert!(js.contains("const _file = {"));
    assert!(js.contains("state.p = Math.pow(2, 3);"));
    assert!(js.contains("state.up = _text.upper(\"trix\");"));
    assert!(js.contains("_list.push(state.cfg.tags, \"v06\");"));
    assert!(js.contains("state.raw = _json.stringify(state.cfg);"));
    assert!(js.contains(
        "state.loaded = _json.parse(state.content, { kind: \"struct\", name: \"Config\", fields: { name: { kind: \"text\" }, version: { kind: \"num\" }, tags: { kind: \"list\", item: { kind: \"text\" } } } });"
    ));
    assert!(!js.contains("await Math."));
    assert!(!js.contains("_math."));
    assert!(!js.contains("await _text."));
    assert!(!js.contains("await _json."));
    assert!(js.contains("await _file.write(\"/tmp/trix_cg.json\", state.raw, _ctrl.signal);"));
    assert!(js.contains("state.ok = (await _file.exists(\"/tmp/trix_cg.json\", _ctrl.signal));"));
    assert!(js.contains("state.content = (await _file.read(\"/tmp/trix_cg.json\", _ctrl.signal));"));
    assert!(js.contains("if (_ctrl.signal.aborted) return;"));
}

#[test]
fn generates_try_catch_throw_and_async_while_abort() {
    let src = r#"
fn safeVal(num: x) -> num (
  try (
    if x <= 0 then throw 'neg'
    return x
  ) catch (err) (
    return text:len(err)
  )
)

vars(
  num: v
)

main(
  try (
    attribute:v = safeVal(-1)
  ) catch (err) (
    console:printLine('err: ' err)
  )
  while (console:readBool('? ')) (
    console:printLine('loop')
  )
)

load:main()
"#;
    let js = compile(src);

    // throw new Error(...)
    assert!(js.contains("throw new Error(\"neg\");"));

    // Separa trecho da fn pura e do bloco main
    let fn_start = js.find("function _fn_safeVal(").expect("fn _fn_safeVal");
    let block_start = js.find("async function _block_main(").expect("block _block_main");
    let fn_js = &js[fn_start..block_start];
    let block_js = &js[block_start..];

    // catch na fn pura: try { ... } catch (_raw_err_...) sem _ctrl.signal.aborted
    assert!(fn_js.contains("try {"));
    assert!(fn_js.contains("} catch (_raw_err_"));
    assert!(fn_js.contains("instanceof Error ?"));
    assert!(fn_js.contains(": String(_raw_err_"));
    assert!(!fn_js.contains("_ctrl.signal.aborted"));

    // catch no bloco: try { ... } catch (_raw_err_...) COM if (_ctrl.signal.aborted) return;
    assert!(block_js.contains("try {"));
    assert!(block_js.contains("} catch (_raw_err_"));
    assert!(block_js.contains("if (_ctrl.signal.aborted) return;"));
    assert!(block_js.contains("instanceof Error ?"));
    assert!(block_js.contains(": String(_raw_err_"));

    // while com condição assíncrona emite if (_ctrl.signal.aborted) return; logo após fechar }
    let while_pos = block_js
        .find("while ((await _console.readBool(\"? \", _ctrl.signal))) {")
        .expect("while async");
    let after_while = &block_js[while_pos..];
    assert!(after_while.contains("}\n    if (_ctrl.signal.aborted) return;"));
}

#[test]
fn generates_time_http_and_async_throw_abort() {
    let src = r#"
main(
  vars(
    num: t0
    text: a, b, c
  )
  attribute:t0 = time:now()
  time:sleep(10)
  attribute:a = http:get('http://127.0.0.1/hello')
  attribute:b = http:post('http://127.0.0.1/echo', 'hi')
  attribute:c = http:postJson('http://127.0.0.1/api', '{"k":1}')
  throw file:read('/tmp/err.txt')
)

load:main()
"#;
    let js = compile(src);

    // Runtime contém _time e _http
    assert!(js.contains("const _time = {"));
    assert!(js.contains("const _http = {"));

    let block_start = js.find("async function _block_main()").expect("_block_main");
    let block_js = &js[block_start..];

    // time:now() é síncrono (sem await e sem _ctrl.signal)
    assert!(block_js.contains("_local_t0 = _time.now();"));
    assert!(!block_js.contains("await _time.now("));
    assert!(!block_js.contains("_time.now(_ctrl.signal)"));

    // time:sleep(10) é assíncrono com _ctrl.signal + checagem cooperativa de abort
    assert!(block_js.contains("await _time.sleep(10, _ctrl.signal);"));
    assert!(block_js.contains("await _time.sleep(10, _ctrl.signal);\n    if (_ctrl.signal.aborted) return;"));

    // http:get / post / postJson com await e _ctrl.signal
    assert!(block_js.contains("(await _http.get(\"http://127.0.0.1/hello\", _ctrl.signal))"));
    assert!(block_js.contains("(await _http.post(\"http://127.0.0.1/echo\", \"hi\", _ctrl.signal))"));
    assert!(block_js.contains("(await _http.postJson(\"http://127.0.0.1/api\", \"{\\\"k\\\":1}\", _ctrl.signal))"));

    // throw assíncrono emite const _throw_... + abort check + throw new Error(_throw_...)
    assert!(block_js.contains("const _throw_0 = (await _file.read(\"/tmp/err.txt\", _ctrl.signal));"));
    assert!(block_js.contains("const _throw_0 = (await _file.read(\"/tmp/err.txt\", _ctrl.signal));\n    if (_ctrl.signal.aborted) return;\n    throw new Error(_throw_0);"));
}

#[test]
fn generates_list_remove_at_and_else_if_chain() {
    let src = r#"
vars(
  list<num>: scores
  num: removed, opt
)

main(
  attribute:scores = [10, 20, 30]
  list:removeAt(scores, 0)
  attribute:removed = list:removeAt(scores, 1)
  if opt == 1 then
    console:printLine('um')
  else if opt == 2 then
    console:printLine('dois')
  else
    console:printLine('outro')
  end
)

load:main()
"#;
    let js = compile(src);

    // Runtime contém removeAt com validação e RangeError
    assert!(js.contains("removeAt(arr, idx) {"));
    assert!(js.contains("return arr.splice(idx, 1)[0];"));

    // Chamadas síncronas (sem await) como statement e expressão
    assert!(js.contains("_list.removeAt(state.scores, 0);"));
    assert!(js.contains("state.removed = _list.removeAt(state.scores, 1);"));
    assert!(!js.contains("await _list.removeAt"));

    // Cadeia else if gera else { if (...) { ... } else { ... } }
    assert!(js.contains("if ((state.opt === 1)) {"));
    assert!(js.contains("} else {\n      if ((state.opt === 2)) {"));
}
