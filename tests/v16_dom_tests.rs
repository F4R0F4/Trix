use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::{codegen, semantic, Target};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn trix_bin() -> &'static str {
    env!("CARGO_BIN_EXE_trix")
}

fn analyze_for(src: &str, target: Target) -> Result<semantic::SemanticContext, String> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    semantic::analyze_for_target(&program, target).map_err(|errs| {
        errs.iter()
            .map(|e| format!("{}: {}", e.code, e.message))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn compile_for(src: &str, target: Target) -> String {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    let ctx = semantic::analyze_for_target(&program, target).expect("semantica ok");
    codegen::javascript::generate_for_target(&program, &ctx, target)
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(name: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("trix_v16_dom_{pid}_{id}_{name}"));
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn dom_all_12_actions_typecheck_and_accept_allowed_interpolations() {
    let src = r#"
vars(
  num: count
  text: name, val, ev, clicked
)

main(
  attribute:count = 7
  attribute:name = 'Trix'
  dom:appendCss('.box { color: ' '#E63946' '; }')
  dom:setCss('theme', ':root { --n: ' count '; }')
  dom:setHtml('#app', '<p>Ola ' name ' #' count '</p>')
  dom:setText('#title', 'Total: ' count)
  dom:appendHtml('#app', '<span>Item ' count '</span>')
  dom:setValue('#input', 'abc')
  attribute:val = dom:value('#input')
  dom:addClass('#app', 'ready')
  dom:removeClass('#app', 'ready')
  attribute:ev = dom:waitEvent('#input', 'change')
  attribute:clicked = dom:waitClick(['#btn-ok', '#btn-cancel'])
  dom:remove('#modal-bg')
)

load:main()
"#;
    analyze_for(src, Target::Web).expect("todas as 12 acoes dom: devem tipar em Target::Web");
}

#[test]
fn dom_rejects_interpolation_in_disallowed_positions() {
    let cases = [
        ("selector in setHtml", "main(\n  dom:setHtml('#a' 'b', '<p>ok</p>')\n)\n"),
        ("selector in setText", "main(\n  dom:setText('#a' 'b', 'ok')\n)\n"),
        ("selector in appendHtml", "main(\n  dom:appendHtml('#a' 'b', '<p>ok</p>')\n)\n"),
        ("id in setCss", "main(\n  dom:setCss('theme' '1', 'body{}')\n)\n"),
        ("selector in remove", "main(\n  dom:remove('#m' '1')\n)\n"),
        ("selector in value", "vars(\n  text: v\n)\nmain(\n  attribute:v = dom:value('#i' '1')\n)\n"),
        ("selector in setValue", "main(\n  dom:setValue('#i' '1', 'ok')\n)\n"),
        ("value in setValue", "main(\n  dom:setValue('#i', 'a' 'b')\n)\n"),
        ("selector in addClass", "main(\n  dom:addClass('#a' '1', 'c')\n)\n"),
        ("cls in addClass", "main(\n  dom:addClass('#a', 'c' '1')\n)\n"),
        ("cls in removeClass", "main(\n  dom:removeClass('#a', 'c' '1')\n)\n"),
        ("selector in waitEvent", "vars(\n  text: r\n)\nmain(\n  attribute:r = dom:waitEvent('#a' '1', 'click')\n)\n"),
        ("event in waitEvent", "vars(\n  text: r\n)\nmain(\n  attribute:r = dom:waitEvent('#a', 'cl' 'ick')\n)\n"),
        ("selectors in waitClick", "vars(\n  text: r\n)\nmain(\n  attribute:r = dom:waitClick('#a' '#b')\n)\n"),
    ];

    for (label, src) in cases {
        let err = analyze_for(src, Target::Web)
            .expect_err(&format!("deveria rejeitar interpolacao em {label}"));
        assert!(
            err.contains("E037") || err.contains("interpol"),
            "erro inesperado para {label}: {err}"
        );
    }
}

#[test]
fn dom_rejects_void_actions_in_expression_position() {
    let cases = [
        ("setHtml", "dom:setHtml('#a', '<p>x</p>')"),
        ("setText", "dom:setText('#a', 'x')"),
        ("appendHtml", "dom:appendHtml('#a', '<p>x</p>')"),
        ("appendCss", "dom:appendCss('body{}')"),
        ("setCss", "dom:setCss('k', 'body{}')"),
        ("remove", "dom:remove('#a')"),
        ("setValue", "dom:setValue('#a', 'x')"),
        ("addClass", "dom:addClass('#a', 'c')"),
        ("removeClass", "dom:removeClass('#a', 'c')"),
    ];

    for (name, call) in cases {
        let src = format!("vars(\n  text: out\n)\nmain(\n  attribute:out = {call}\n)\n");
        let err = analyze_for(&src, Target::Web)
            .expect_err(&format!("dom:{name} e void e deve falhar em expressao"));
        assert!(
            err.contains("E031"),
            "esperado E031 para dom:{name} em expressao, obtido: {err}"
        );
    }
}

#[test]
fn dom_purity_e034_in_pure_fn_and_let() {
    let fn_stmt_src = r#"
fn render() -> num (
  dom:setText('#a', 'hi')
  return 1
)
"#;
    let err = analyze_for(fn_stmt_src, Target::Web).expect_err("dom: em fn deve falhar");
    assert!(err.contains("E034"), "esperado E034 em fn (stmt), obtido: {err}");

    let fn_expr_src = r#"
fn readInput() -> text (
  return dom:value('#in')
)
"#;
    let err = analyze_for(fn_expr_src, Target::Web).expect_err("dom:value em fn deve falhar");
    assert!(err.contains("E034"), "esperado E034 em fn (expr), obtido: {err}");

    let let_src = r#"
vars(
  text: cur
)
let (dom:value('#in') = cur)
"#;
    let err = analyze_for(let_src, Target::Web).expect_err("dom:value em let deve falhar");
    assert!(err.contains("E034"), "esperado E034 em let, obtido: {err}");
}

#[test]
fn dom_target_node_rejected_with_e039_via_api_and_cli_json() {
    let src = r#"
vars(
  text: clicked
)
main(
  dom:setText('#app', 'hello')
  attribute:clicked = dom:waitClick(['#btn'])
)
load:main()
"#;
    // API check
    let err = analyze_for(src, Target::Node).expect_err("dom: em Target::Node deve falhar");
    assert!(
        err.contains("E039") && err.contains("--target=web"),
        "esperado E039 com --target=web via API, obtido: {err}"
    );

    // CLI check --json (default --target=node)
    let txr = TempFile::new("dom_on_node.txr");
    fs::write(&txr.path, src).expect("gravar txr");

    let json_out = Command::new(trix_bin())
        .args(["check", "--json", "--target=node"])
        .arg(&txr.path)
        .output()
        .expect("executar trix check --json --target=node");
    assert!(
        !json_out.status.success(),
        "trix check --json --target=node deve falhar com dom:"
    );
    let stdout = String::from_utf8_lossy(&json_out.stdout);
    assert!(
        stdout.contains("\"ok\":false")
            && stdout.contains("\"code\":\"E039\"")
            && stdout.contains("\"hint\":")
            && stdout.contains("--target=web"),
        "esperado JSON com E039 + hint para dom: em node, obtido:\n{stdout}"
    );
}

#[test]
fn dom_treeshaking_omits_when_unused_and_emits_zero_node_imports_when_used() {
    let no_dom_src = r#"
vars(
  num: x
)
main(
  attribute:x = 10
  console:printLine('x=' x)
)
load:main()
"#;
    let js_no_dom = compile_for(no_dom_src, Target::Web);
    assert!(
        !js_no_dom.contains("const _dom") && !js_no_dom.contains("_domCssSet"),
        "bundle sem dom: nao deve conter _dom:\n{js_no_dom}"
    );

    let with_dom_src = r#"
main(
  dom:setText('#app', 'ok')
)
load:main()
"#;
    let js_with_dom = compile_for(with_dom_src, Target::Web);
    assert!(
        js_with_dom.contains("const _dom ="),
        "bundle com dom: deve conter const _dom:\n{js_with_dom}"
    );
    assert!(
        !js_with_dom.contains("node:"),
        "bundle com dom: nao pode conter node:*:\n{js_with_dom}"
    );
}

#[test]
fn dom_runtime_executes_in_node_with_mock_dom_including_dedup_events_and_kill_abort() {
    let src = r#"
vars(
  text: readVal, clickedId, eventSel, abortedClick, abortedEvent
)

runBasic(
  dom:appendCss('.a{color:red}')
  dom:appendCss('.a{color:red}')
  dom:appendCss('.b{color:blue}')
  dom:setCss('accent', ':root{--c:red}')
  dom:setCss('accent', ':root{--c:cyan}')
  dom:setHtml('#app', '<h1>Init</h1>')
  dom:appendHtml('#app', '<p>More</p>')
  dom:setText('#title', 'Titulo ' (42))
  dom:setValue('#name-input', 'Ana')
  attribute:readVal = dom:value('#name-input')
  dom:addClass('#app', 'active')
  dom:addClass('#app', 'temp')
  dom:removeClass('#app', 'temp')
  dom:remove('#stale')
)

runModal(
  attribute:clickedId = dom:waitClick(['#btn-ok', '#btn-cancel'])
)

runEvent(
  attribute:eventSel = dom:waitEvent('#name-input', 'change')
)

hangClick(
  attribute:abortedClick = 'waiting'
  attribute:abortedClick = dom:waitClick(['#btn-ok'])
  attribute:abortedClick = 'after-abort-should-not-run'
)

hangEvent(
  attribute:abortedEvent = 'waiting'
  attribute:abortedEvent = dom:waitEvent('#name-input', 'input')
  attribute:abortedEvent = 'after-abort-should-not-run'
)
"#;

    let js = compile_for(src, Target::Web);
    let mjs = TempFile::new("runtime_dom.mjs");
    fs::write(&mjs.path, &js).expect("gravar runtime_dom.mjs");
    let url = format!("file://{}", mjs.path.display());

    let harness = format!(
        r#"
class MockClassList {{
  constructor() {{ this.set = new Set(); }}
  add(c) {{ this.set.add(c); }}
  remove(c) {{ this.set.delete(c); }}
  has(c) {{ return this.set.has(c); }}
}}

class MockElement {{
  constructor(tag, id = null) {{
    this.tagName = tag.toUpperCase();
    this.id = id;
    this.innerHTML = '';
    this.textContent = '';
    this.value = '';
    this.removed = false;
    this.attrs = new Map();
    this.classList = new MockClassList();
    this.listeners = new Map();
  }}
  setAttribute(k, v) {{ this.attrs.set(k, String(v)); }}
  getAttribute(k) {{ return this.attrs.get(k) ?? null; }}
  insertAdjacentHTML(pos, html) {{
    if (pos === 'beforeend') this.innerHTML += html;
  }}
  remove() {{
    this.removed = true;
    if (this.id) elements.delete('#' + this.id);
  }}
  addEventListener(type, fn, opts = {{}}) {{
    if (opts.signal?.aborted) return;
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    const entry = {{ fn, once: !!opts.once }};
    this.listeners.get(type).add(entry);
    if (opts.signal) {{
      opts.signal.addEventListener('abort', () => {{
        this.listeners.get(type)?.delete(entry);
      }}, {{ once: true }});
    }}
  }}
  dispatch(type) {{
    const set = this.listeners.get(type);
    if (!set) return;
    for (const entry of [...set]) {{
      if (entry.once) set.delete(entry);
      entry.fn({{ type, target: this }});
    }}
  }}
  listenerCount(type) {{
    return this.listeners.get(type)?.size ?? 0;
  }}
}}

const headChildren = [];
const elements = new Map([
  ['#app', new MockElement('div', 'app')],
  ['#title', new MockElement('h1', 'title')],
  ['#name-input', new MockElement('input', 'name-input')],
  ['#stale', new MockElement('div', 'stale')],
  ['#btn-ok', new MockElement('button', 'btn-ok')],
  ['#btn-cancel', new MockElement('button', 'btn-cancel')],
]);

globalThis.document = {{
  head: {{
    appendChild(node) {{ headChildren.push(node); return node; }},
    querySelector(sel) {{
      const m = /^style\[data-trix-css="(.+)"\]$/.exec(sel);
      if (!m) return null;
      const key = m[1].replace(/\\(["\\])/g, '$1');
      return headChildren.find(n => n.tagName === 'STYLE' && n.getAttribute('data-trix-css') === key) ?? null;
    }},
  }},
  createElement(tag) {{ return new MockElement(tag); }},
  querySelector(sel) {{ return elements.get(sel) ?? null; }},
}};

const {{ state, load, kill }} = await import('{url}');

// 1. Basic DOM mutations + CSS dedup + setCss update
await load.runBasic();
const plainStyles = headChildren.filter(n => !n.getAttribute('data-trix-css'));
if (plainStyles.length !== 2) throw new Error('appendCss dedup falhou: esperado 2, obtido ' + plainStyles.length);
const accentStyles = headChildren.filter(n => n.getAttribute('data-trix-css') === 'accent');
if (accentStyles.length !== 1) throw new Error('setCss deveria criar 1 style, obtido ' + accentStyles.length);
if (accentStyles[0].textContent !== ':root{{--c:cyan}}') throw new Error('setCss nao atualizou: ' + accentStyles[0].textContent);
if (elements.get('#app').innerHTML !== '<h1>Init</h1><p>More</p>') throw new Error('setHtml/appendHtml falhou');
if (elements.get('#title').textContent !== 'Titulo 42') throw new Error('setText falhou: ' + elements.get('#title').textContent);
if (state.readVal !== 'Ana') throw new Error('value/setValue falhou: ' + state.readVal);
if (!elements.get('#app').classList.has('active') || elements.get('#app').classList.has('temp')) throw new Error('addClass/removeClass falhou');
if (elements.has('#stale')) throw new Error('remove falhou');

// 2. waitClick resolves '#btn-ok' and cleans up '#btn-cancel' listener
const modalPromise = load.runModal();
if (elements.get('#btn-ok').listenerCount('click') !== 1 || elements.get('#btn-cancel').listenerCount('click') !== 1) {{
  throw new Error('waitClick deveria registrar listeners em ambos os botoes');
}}
elements.get('#btn-ok').dispatch('click');
await modalPromise;
if (state.clickedId !== '#btn-ok') throw new Error('waitClick retornou ' + state.clickedId);
if (elements.get('#btn-cancel').listenerCount('click') !== 0) {{
  throw new Error('waitClick nao limpou listener de #btn-cancel');
}}

// 3. waitEvent resolves selector on event
const eventPromise = load.runEvent();
elements.get('#name-input').dispatch('change');
await eventPromise;
if (state.eventSel !== '#name-input') throw new Error('waitEvent retornou ' + state.eventSel);

// 4. kill: aborts waitClick cleanly and removes listener
const hangClickPromise = load.hangClick();
if (elements.get('#btn-ok').listenerCount('click') !== 1) throw new Error('listener de hangClick ausente');
kill.hangClick();
await hangClickPromise;
if (state.abortedClick !== '') throw new Error('kill:hangClick deveria resolver "" e sair antes da proxima linha, obtido: ' + state.abortedClick);
if (elements.get('#btn-ok').listenerCount('click') !== 0) throw new Error('kill:hangClick nao removeu listener');

// 5. kill: aborts waitEvent cleanly and removes listener
const hangEventPromise = load.hangEvent();
if (elements.get('#name-input').listenerCount('input') !== 1) throw new Error('listener de hangEvent ausente');
kill.hangEvent();
await hangEventPromise;
if (state.abortedEvent !== '') throw new Error('kill:hangEvent deveria resolver "" e sair antes da proxima linha, obtido: ' + state.abortedEvent);
if (elements.get('#name-input').listenerCount('input') !== 0) throw new Error('kill:hangEvent nao removeu listener');

console.log('V16_DOM_RUNTIME_OK');
"#
    );

    let out = Command::new("node")
        .args(["--input-type=module", "-e", &harness])
        .output()
        .expect("executar harness Node ESM");
    assert!(
        out.status.success(),
        "harness mock DOM falhou:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("V16_DOM_RUNTIME_OK"),
        "saida inesperada do harness mock DOM:\n{stdout}"
    );
}
