# Contexto do Projeto — Trix (`.txr`) v1.6.0

Este arquivo existe para dar contexto imediato a qualquer IA (ou pessoa) que continuar o desenvolvimento da linguagem **Trix** em outro PC.

> **Fonte da verdade da gramática e semântica:** leia sempre [SPEC.md](./SPEC.md) antes de alterar lexer, parser, semântica ou codegen. Para consulta rápida completa da `v1.6.0` (regras, precedência, stdlib incluindo `dom:`, CLI, `trix desktop`, `trix lsp`, `--target=web`, `trix dev` e armadilhas), use [docs/REFERENCE.md](./docs/REFERENCE.md).

---

## 1. Visão Geral

- **Linguagem:** Trix (extensão `.txr`), versão atual `v1.6.0`
- **Compilador & Workspace:** Cargo workspace (`members = [".", "crates/trix-lsp", "crates/trix-desktop"]`, Rust `edition = "2021"`). O compilador `trix` na raiz mantém **zero dependências externas**; o servidor LSP oficial reside isolado em `crates/trix-lsp` (`lsp-server` + `lsp-types`) e a casca desktop nativa WebView reside isolada em `crates/trix-desktop` (`tao` + `wry` + `serde` + `serde_json`).
- **Alvo de transpilação:** JavaScript ESModules (`.mjs`) para Node.js / Bun / navegador
- **Objetivos de design:**
  - Sintaxe legível e próxima da fala humana (blocos `nome( ... )`, sem `{}` nem `;`).
  - Reatividade nativa (`attribute:` para atribuição imediata e `let (expr = destino)` para fórmulas lazy/reativas).
  - Ciclo de vida explícito de blocos (`load:` idempotente e `kill:` com cancelamento real via `AbortController`).
  - Funções puras tipadas (`fn`/`return`) síncronas com recursão direta/indireta e checagem de retorno garantido.
  - Coleções tipadas recursivas (`list<T>` multidimensional, `map<K, V>` com chaves primitivas `num|text|char|bool`), módulos nativos síncronos `list:` e `map:` (com suporte a caminhos mutáveis encadeados) e iteração `for (item in lista)` com `RangeError` explícito em runtime.
  - Registros tipados (`struct`), construtores nomeados (`Nome(campo = val)`) e padrão (`Nome()`), acesso/escrita encadeada de campos (`.`) e `list<Struct>`.
  - Biblioteca padrão (Stdlib) tipada (11 módulos): `math:`, `text:`, `json:` (síncronos e puros, sem `any`, com validação recursiva de schema em `json:parse`) e `convert:` (`toText`/`toNum`/`toBool`, puro e síncrono), além dos impuros `console:`, `file:` (assíncrono sobre `node:fs/promises` com `AbortController`), `time:` (`time:now()` síncrono/impuro e `time:sleep(ms)` assíncrono com `clearTimeout` no `abort`), `http:` (`http:get`/`post`/`postJson` sobre `fetch` nativo com `AbortController`) e **`dom:`** (12 ações para HTML, CSS, inputs, classes e eventos `waitEvent`/`waitClick` com `AbortController`, exclusivo de `--target=web`).
  - Módulos e múltiplos arquivos (`import`) com grafo transitivo/diamante deduplicado, `SourceMap` multi-arquivo, diagnósticos estruturados (`E001`–`E039` + `hint:` cirúrgicos) e emissão em bundle único `.mjs` com **tree-shaking do runtime** e alvos `Target::Node` / `Target::Web` (`--target=web`).
  - Tratamento de erros tipado (`try`/`catch`/`throw`) em blocos e funções puras `fn`, com integração cooperativa ao `AbortController`.
  - CLI oficial completa (`build`, `run`, `dev`, `lsp`, `desktop`, `check`, `check --json`, `fmt` in-place/`--check`/`--stdin`, `--target=node|--target=web`, `--port`, `--title`, `--width`, `--height`, `--version`, `--help`), casca desktop nativa WebView `trix-desktop` (`crates/trix-desktop/` com protocolo `trix://` e IPC `window.trixDesktop`), servidor LSP `trix-lsp` (`crates/trix-lsp/`), servidor dev com live reload via SSE (`src/dev_server.rs`), formatador determinístico/idempotente (`src/formatter.rs`), extensão VS Code `1.6.0` com cliente LSP zero-dep (`editors/vscode/`) e CI GitHub Actions (`.github/workflows/ci.yml`).
  - Zero ambiguidade semântica para IAs e interoperabilidade direta com o ecossistema JS.

---

## 2. Estado Atual (Verificado em 25/12/2026)

- Pipeline completo implementado e funcionando ponta a ponta:
  `Loader (import graph + SourceMap) -> Lexer -> Parser (AST) -> Análise Semântica (símbolos, tipos, pureza, retorno garantido, regras e ciclos em let) -> Codegen JS ESModule (bundle único .mjs)`
- **`cargo test --workspace`:** **198/198 testes passando**, **0 erros**, **0 warnings**:
  - Crate `trix` (**166/166 ok**):
    - `src/dev_server.rs` (`dev_server::tests`): **6/6 ok**
    - `src/diagnostics.rs` (`diagnostics::tests`): **5/5 ok**
    - `src/formatter.rs` (`formatter::tests`): **11/11 ok**
    - `src/lexer.rs` (`lexer::tests`): **15/15 ok**
    - `tests/parser_tests.rs`: **22/22 ok**
    - `tests/loader_tests.rs`: **6/6 ok**
    - `tests/semantic_tests.rs`: **48/48 ok**
    - `tests/codegen_tests.rs`: **15/15 ok**
    - `tests/formatter_tests.rs`: **9/9 ok**
    - `tests/diagnostics_v11_tests.rs`: **5/5 ok**
    - `tests/convert_tests.rs`: **3/3 ok**
    - `tests/map_and_nested_tests.rs`: **7/7 ok**
    - `tests/v13_target_dev_tests.rs`: **7/7 ok**
    - `tests/v16_dom_tests.rs`: **7/7 ok**
  - Crate `trix-lsp` (**19/19 ok**):
    - `crates/trix-lsp/src/position.rs` (`position::tests`): **5/5 ok**
    - `crates/trix-lsp/src/analysis.rs` (`analysis::tests`): **5/5 ok**
    - `crates/trix-lsp/tests/lsp_integration_tests.rs`: **9/9 ok** (JSON-RPC 2.0 real via `stdio`)
  - Crate `trix-desktop` (**13/13 ok**):
    - `crates/trix-desktop/src/compiler.rs`, `ipc.rs`, `protocol.rs`: **13/13 ok**
- **Recursos `v1.6.0` implementados e validados:**
  - **Módulo nativo `dom:` (`src/semantic/type_checker.rs`, `src/codegen/javascript.rs`):** 12 ações tipadas (`setHtml`, `setText`, `appendHtml`, `appendCss` com dedup de `<style>`, `setCss` por chave `data-trix-css`, `remove`, `value`, `setValue`, `addClass`, `removeClass`, `waitEvent` e `waitClick` canceláveis via `AbortController`), interpolação seletiva, pureza `E034`, validação de alvo `E039` em `--target=node` e tree-shaking (`RuntimeUsage::uses_dom`).
  - **Showcase de Modal Nativo (`examples/modal_demo/`):** `index.html` mínimo + `app.txr` construindo toda a UI, CSS, tema dinâmico e modal `modalConfirmacao` 100% em Trix.
  - **`trix-lsp` + Extensão VS Code `1.6.0`:** 11 módulos na stdlib (`dom:` em `completion` e `hover`), auto-detecção de `Target::Web` em `trix-lsp` (zero falso-positivo `E039`) e grammar/autocomplete da extensão VS Code atualizados.
- **Recursos `v1.5.0` implementados e validados:**
  - **Casca Desktop Nativa `trix-desktop` (`crates/trix-desktop/`):** membro isolado do Cargo workspace (`tao` + `wry` + `serde` + `serde_json`, mantendo `trix` raiz zero-dep), compilação automática `--target=web` via lib `trix`, custom protocol `trix://localhost/...` (zero portas TCP, MIME types, proteção path traversal `403`) e ponte IPC `window.trixDesktop` (`setTitle`, `close`, `storageSave`, `storageLoad` com sanitização estrita de chave).
  - **Subcomando `trix desktop` (`src/main.rs`):** delega para `trix-desktop` ao lado do binário `trix` ou no `PATH` (helper unificado `run_companion_binary` com `trix lsp`).
  - **Showcase Desktop Nativo (`examples/desktop_demo/`):** `app.txr` + `index.html` exercitando `struct Note`, `map<text, Note>`, `fn`, `let`, `convert:`, `json:stringify`/`parse`, `try`/`catch` e `window.trixDesktop` com fallback gracioso para navegador (`trix dev`).
  - **CI atualizado (`.github/workflows/ci.yml`):** instalação de `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libjavascriptcoregtk-4.1-dev` e `libsoup-3.0-dev` no Ubuntu, executando `cargo test --workspace` e `cargo build --workspace`.
- **Recursos `v1.4.0` implementados e validados:**
  - **Cargo Workspace (`Cargo.toml`, `crates/trix-lsp/`):** `trix` na raiz preservado 100% zero-dep; `load_program_with_overlays` em `src/loader.rs`, spans de declaração em `src/semantic/symbols.rs` e subcomando `trix lsp` em `src/main.rs`.
  - **Language Server `trix-lsp` (`crates/trix-lsp/`):** diagnósticos em memória multi-arquivo (`E0xx` + `hint:` + limpeza `[]`), `hover`, `definition` cross-file, `completion` (`:` e `.`), `formatting` via `trix::formatter` e conversão UTF-8 ↔ UTF-16 exata.
  - **Extensão VS Code `1.4.0` (`editors/vscode/`):** cliente LSP JSON-RPC 2.0 zero-dep sobre `stdio`, setting `trix.lspPath` (em `restrictedConfigurations`) e fallback automático para `trix check --json` + `trix fmt --stdin` + autocomplete local.
- **Recursos `v1.3.0` implementados e validados:**
  - **Tree-shaking do runtime JS (`src/codegen/javascript.rs`):** `RuntimeUsage::scan` emite apenas módulos (`_console`, `_list`, `_map`, `_math`, `_text`, `_json`, `_convert`, `_file`, `_time`, `_http`) e imports `node:*` efetivamente usados.
  - **Alvo `Target::Web` (`--target=web` em `src/lib.rs`, `src/semantic/*`, `src/codegen/javascript.rs`, `src/main.rs`):** rejeita estaticamente `file:*` e `console:read*` com diagnóstico **`E039`** + `hint:` (texto e `check --json`), gera bundle 100% livre de `node:*` e exporta `load`, `kill`, `state` e todas as funções puras `fn`.
  - **Servidor dev com live reload (`src/dev_server.rs`, `trix dev <arquivo.txr> [--port <n>]`):** HTTP/1.1 zero deps em `127.0.0.1`, watch de `.txr` (incluindo imports) e `.html`/`.css`, injeção de SSE (`/__trix_events`) em `.html`, proteção contra path traversal (`403`) e resiliência/recuperação automática em erros de compilação.
  - **Showcase Web 100% Browser (`examples/web_demo/`):** `app.txr` + `index.html` (sem `server.mjs`) validado com `fmt --check`, `check --json --target=web` e execução ESM no Node.js.
  - **Extensão VS Code `1.3.0` (`editors/vscode/package.json`):** versão atualizada preservando `capabilities.untrustedWorkspaces`.
- **Recursos `v1.2.0` implementados e validados:**
  - **Mapas tipados `map<K, V>` e coleções recursivas (`list<list<T>>`, `list<map<K, V>>`, `map<K, list<T>>`):** palavra reservada `map` (32 reservadas), chaves primitivas (`num`/`text`/`char`/`bool`, `E031` para não primitivas), literais `map(k = v)` / `map()` (`E011` para `:`, `E038` para `map()` sem contexto), detecção recursiva de ciclos em `struct` (`E035`), indexação/mutação encadeada (`matrix[i][j]`, `byId[id].tags[0]`) e `RangeError` em chave ausente.
  - **Módulo nativo síncrono `map:`:** 5 puros (`len`, `has`, `getOr`, `keys`, `values`) e 3 mutadores (`set`, `remove` como stmt/expr, `clear`), integrados a blocos, `fn` puras e `let`.
  - **JSON com `map<text, V>` e coleções aninhadas:** `json:stringify` e `json:parse` suportam `list<list<T>>` e `map<text, V>` recursivamente (rejeitando `K != text` com `E031`).
  - **Extensão VS Code `1.2.0` (`editors/vscode/`):** grammar atualizada (`map` em tipos e módulos), autocomplete completo de `map:` (8 ações) e snippets `map` / `map-lit`.
  - **Demo `examples/v12_demo.txr`:** validado com `fmt --check`, `check --json` e `run` no Node.js.
- **Recursos `v1.1.0` implementados e validados:**
  - **Diagnósticos estruturados (`E001`–`E038` + `hint:` cirúrgicos):** códigos padronizados em lexer (`E001`–`E003`), parser (`E010`–`E012`), loader (`E020`–`E022`) e semântica (`E030`–`E038`) com hints acionáveis para erros frequentes (incluindo `+` com `text` e sugestões `convert:*`).
  - **CLI `trix check --json <arquivo.txr>`:** saída JSON manual zero deps em `stdout` (`{ ok, file, diagnostics }`), `exit 0`/`1`, sem poluir `stderr` (inclusive em `E020`).
  - **Módulo puro e síncrono `convert:`:** `convert:toText`, `convert:toNum` (rejeitando `''` e inválidos com `Error`) e `convert:toBool` (`num`/`text`, lançando `Error` se inválido), utilizável em blocos, `fn` puras e `let`.
  - **Extensão VS Code `1.1.0` (`editors/vscode/`):** `trix check --json` com `diag.code`, `hint` e fallback para binários `< 1.1.0`, além de autocomplete `convert:`.
  - **Demo `examples/v11_demo.txr`:** validado com `fmt --check`, `check --json` e `run` no Node.js.
- **Recursos `v1.0.1` implementados e validados:**
  - **Encadeamento `else if` (`src/parser/parser.rs`, `src/formatter.rs`):** `if ... then ... else if ... then ... else ... end` desaçucarado em `Stmt::If` aninhado em `else_body` com único `end`, mantendo retrocompatibilidade total com `else\n  if ... end\nend` e formatação determinística/idempotente.
  - **`list:removeAt(xs, idx) -> T` (`src/semantic/type_checker.rs`, `src/codegen/javascript.rs`, `editors/vscode/extension.js`):** mutador síncrono aceito como instrução ou expressão (inclusive em caminhos mutáveis de `struct`/lista), validando índice inteiro/limites com `RangeError` em runtime e autocomplete no VS Code.
  - **Isolamento de escopo em `fn` pura (`src/semantic/type_checker.rs`):** parâmetros, `vars(...)` locais, `for` e `catch` dentro de `fn` não colidem mais com `vars(...)` globais (mantendo bloqueio de shadowing local dentro da `fn` e em blocos impuros).
  - **Dogfooding `examples/task_manager/`:** menu refatorado com `else if`, opção `4) Remover` (`list:removeAt` + persistência JSON, `5) Sair`), parâmetro `targetId` em `models.txr` comprovando isolamento multi-arquivo, validado E2E no Node.js (inclusão, listagem, conclusão, remoção e recarga do disco).
- **Recursos `v1.0.0` implementados e validados:**
  - **Formatador oficial (`src/formatter.rs`):** validação prévia com `Lexer` + `Parser`, indentação determinística de 2 espaços, preservação integral de comentários `<>` e strings `'...'`, suporte a `) catch (err) (`, blocos parametrizados, `if` inline vs multilinha e garantia de idempotência (`fmt(fmt(src)) == fmt(src)`).
  - **CLI oficial completa (`src/main.rs`):** `trix build` (com alias retrocompatível `trix <arquivo.txr>`), `trix run`, `trix check` (sem emitir `.mjs`), `trix fmt` (in-place, `--check` e `--stdin` sem poluir `stdout` em erro), `--version`/`-V` e `--help`/`-h`.
  - **Extensão VS Code (`editors/vscode/`):** realce TextMate (`.txr`, 31 palavras reservadas), `language-configuration.json`, snippets, formatação via `trix fmt --stdin`, autocomplete contextual para módulos (`:`) e diagnósticos multi-arquivo via `trix check` (zero dependências npm).
  - **GitHub Actions CI (`.github/workflows/ci.yml`):** Rust stable + Node.js 22 rodando `RUSTFLAGS="-D warnings" cargo test`, validação da extensão VS Code, `trix check` e regressão de todos os exemplos no Node.js.
  - **Documentação de release:** `CHANGELOG.md` (Keep a Changelog de `v0.3.0` a `v1.0.0`), `SPEC.md §9`, `README.md`, `Cargo.toml` (`1.0.0`) e `AI_CONTEXT.md`.
- **Recursos `v0.9` implementados e validados no Node.js:**
  - **Módulo `time:` (impuro — proibido em `fn` e `let`):**
    - `time:now()` (`() -> num`): síncrono (`Date.now()`, sem `await` e sem `_ctrl.signal`).
    - `time:sleep(ms)` (`num -> void`): assíncrono com `_ctrl.signal`, `clearTimeout` no evento `abort` (e remoção de listener no `resolve`) para encerrar imediatamente ao dar `kill:` sem prender o event loop.
  - **Módulo `http:` (assíncrono e impuro — proibido em `fn` e `let`):**
    - `http:get(url)`, `http:post(url, body)` (`text/plain; charset=utf-8`) e `http:postJson(url, body)` (`application/json`) usando `fetch` nativo com `{ signal: _ctrl.signal }`.
    - Respostas `!res.ok` (4xx/5xx) lançam `Error("HTTP <status> <statusText>")`, capturáveis via `try`/`catch`. Cancelamento via `AbortController` retorna `""` limpo e o bloco encerra via `if (_ctrl.signal.aborted) return;`.
  - **Polish `throw` assíncrono em blocos:** `Stmt::Throw` com chamada assíncrona em blocos avalia para `const _throw_<id> = ...;`, verifica `if (_ctrl.signal.aborted) return;` e só então executa `throw new Error(_throw_<id>);`.
  - **Demo e documentação:** `examples/v09_demo.txr` adicionado; `Cargo.toml`, `README.md`, `SPEC.md` e `AI_CONTEXT.md` atualizados para `v0.9.0`.
- **Recursos `v0.8` preservados sem regressão:**
  - **Tratamento de erros (`try` / `catch` / `throw`):**
    - `TokenKind::{Try, Catch, Throw}` (31 palavras reservadas), `Stmt::TryCatch` e `Stmt::Throw`.
    - `throw <expr>` exige `text` e compila para `throw new Error(<expr>);`.
    - `catch (err)` cria variável local `err: text` somente-leitura, sem shadowing (globais, parâmetros, `vars` locais, `for` ou `catch` envolvente), extraindo a mensagem via `raw instanceof Error ? raw.message : String(raw)`.
    - Permitido em blocos e em funções puras `fn`; proíbe `let` e `vars(...)` local dentro de `try`/`catch`.
    - Retorno garantido (`stmts_always_return`): `throw` encerra o caminho incondicionalmente e `try`/`catch` garante retorno se e somente se ambos os ramos garantirem `return`/`throw`.
    - Interação com `AbortController`: em blocos, o `catch` emite `if (_ctrl.signal.aborted) return;` como primeira instrução (ausente em `fn` pura).
  - **Polish `while` assíncrono:** `Stmt::While` com condição assíncrona em blocos emite `if (_ctrl.signal.aborted) return;` logo após o fechamento `}`.
  - **Demo e documentação:** `examples/v08_demo.txr` adicionado; `Cargo.toml`, `README.md`, `SPEC.md` e `AI_CONTEXT.md` atualizados para `v0.8.0`.
- **Recursos `v0.7`, `v0.6`, `v0.5`, `v0.4`, `v0.3` e `v0.2` preservados sem regressão:**
  - Módulos multi-arquivo (`import` transitivo, diamante deduplicado, detecção de ciclos, `SourceMap` multi-arquivo, bundle único `.mjs`), Stdlib `math:`, `text:`, `json:` (tipado com validação de schema) e `file:` (`node:fs/promises` + `AbortController`), polish `list:` em caminhos mutáveis de `struct`/lista, registros tipados (`struct`), acesso/escrita de campos (`.`), fábricas `_default_*`, `list<Struct>`, listas tipadas 1D (`list<T>`), módulo síncrono `list:`, indexação segura (`RangeError`), `for-in` sobre listas, funções puras (`fn` / `return` / `->`), cancelamento real de `kill:` (`AbortController`), operadores `not` e `%`, loops `while`/`for` com `break`/`continue`, travas `let` vs `attribute:`, diagnósticos com `linha:coluna` + trecho `^~~~`, CLI `trix run`, e blocos com parâmetros + escopo local.
- **Exemplos validados no Node.js:**
  - `examples/v09_demo.txr` (testado contra servidor `node:http` local efêmero na porta `0`) → `status = 0`, imprime `1. elapsed>=10: true`, `2. GET /hello: hello from trix server`, `3. POST /echo: echo: ola trix`, `4. POST JSON /api: ok=true, echo=PING, count=8`, `5. HTTP 404 caught: HTTP 404 Not Found`, `6. HTTP 500 caught: HTTP 500 Internal Server Error`, `v09_demo done`; cancelamento real via `kill:` validado em `time:sleep(5000)` (~74ms) e `http:get('.../slow')` (~78ms) sem prender o event loop.
  - `examples/v08_demo.txr` via `cargo run -- run examples/v08_demo.txr` → `status = 0`, captura e imprime: `1. custom throw: valor deve ser positivo`, `2. list RangeError: List index out of bounds: 99 (length 3)`, `3. json TypeError: JSON schema mismatch at $.version: expected finite num, got string`, `4. file error: ENOENT: no such file or directory, open '/tmp/trix_nonexistent_v08_demo.txt'` e `v08_demo done`.
  - `examples/v07_multi/main.txr` via `cargo run -- run examples/v07_multi/main.txr` → `status = 0`, imprime `[op #1] INIT USER`, `[op #2] ADD BONUS TAG`, `user=ANA SILVA, tags=3, finalScore=46, ops=2`.
  - `examples/v06_demo.txr` via `cargo run -- run examples/v06_demo.txr` → `status = 0`, imprime `exists=true, name=TRIX STDLIB, v=4`, `tags (4): math, text, json, file`, `parsedTags=alpha + beta, len=11`, `file_contains_name=true`.
  - `TypeError` em runtime validado para `json:parse` com schema incompatível (`TypeError: JSON schema mismatch at $.version: expected finite num, got string`).
  - `examples/v05_demo.txr` via `cargo run -- run examples/v05_demo.txr` → `status = 0`, imprime `guest active=false, nextAge=27, sumAges=52`, `showUser -> Ana (26) role=lead tags=3`, `user: Ana age=26 role=dev`, `user: Ana age=26 role=lead`.
  - `examples/v04_demo.txr` via `cargo run -- run examples/v04_demo.txr` → `status = 0`, imprime `popped=40, len=3, total=65`, `combined len=5, sub len=3`, `sub: 20/30/50`, `name: Ana/Beto/Clara`.
  - `RangeError` em runtime validado para acesso fora dos limites (`List index out of bounds`) e `list:pop` em lista vazia (`Cannot pop from empty list`).
  - `examples/v03_demo.txr` via `cargo run -- run examples/v03_demo.txr` → `status = 0`, imprime `answer=42, sum=15, 5!=120`, `worker step 1`, `worker step 2`, `stopper: aborting worker`, `main done` (cancelando `worker` antes dos passos 3–5).
  - `examples/calc.txr` compilado para `dist/calc.mjs` e validado em regressão:
    - Entrada `10\n2\nk\n` → `status = 0`, imprime `Result of 10 / 2 = 5`, `Press any key to exit...` e `You pressed: k`.
    - Entrada `10\n0\n` → `status = 0`, imprime `Error: values cannot be 0.` e encerra imediatamente via `kill:main()` (sem imprimir `Press any key to exit...`).

---

## 3. Estrutura do Projeto e Responsabilidades

```text
trix/
├── .github/
│   └── workflows/
│       └── ci.yml             # Pipeline CI GitHub Actions (Rust stable + Node 22, -D warnings, VS Code check, demos)
├── Cargo.toml                 # Cargo workspace (`trix` v1.6.0 zero-dep na raiz + membros `crates/trix-lsp`, `crates/trix-desktop`)
├── CHANGELOG.md               # Histórico completo de versões (v0.3.0 até v1.6.0) em Keep a Changelog
├── README.md                  # Apresentação, instalação, CLI completa (`desktop`, `lsp`, `dev`, `--target=web`), `dom:`, extensão VS Code e exemplos
├── SPEC.md                    # Especificação oficial da linguagem v1.6.0
├── AI_CONTEXT.md              # Este arquivo de handoff para próximas IAs
├── crates/
│   ├── trix-lsp/              # Servidor LSP oficial (`lsp-server` + `lsp-types`, diagnósticos em memória, hover, definition, completion, formatting, UTF-16)
│   └── trix-desktop/          # Casca desktop nativa WebView (`tao` + `wry`, protocolo `trix://`, ponte IPC `window.trixDesktop`)
├── editors/
│   └── vscode/                # Extensão oficial VS Code (`trix-lang` 1.6.0, zero deps npm: cliente LSP JSON-RPC 2.0 + fallback `check --json`, grammar, snippets)
├── examples/
│   ├── calc.txr               # Exemplo completo (divisão, condição distribuída, kill, readKey)
│   ├── v02_demo.txr           # Demo v0.2 (not, %, while, for, break/continue, parâmetros e vars local)
│   ├── v03_demo.txr           # Demo v0.3 (fn pura/recursiva, fn em let, kill: com AbortController)
│   ├── v04_demo.txr           # Demo v0.4 (list<T> 1D, módulo list:, indexação, for-in, fn com listas)
│   ├── v05_demo.txr           # Demo v0.5 (struct, acesso/escrita de campos, list<Struct>, fn pura e let reativo)
│   ├── v06_demo.txr           # Demo v0.6 (Stdlib math:, text:, json:, file: e mutação list: em caminhos de struct)
│   ├── v07_multi/             # Demo v0.7 multi-arquivo (common.txr, math_utils.txr, models/user.txr, main.txr)
│   ├── v08_demo.txr           # Demo v0.8 (try/catch/throw capturando erro customizado, RangeError, TypeError e file:)
│   ├── v09_demo.txr           # Demo v0.9 (time:now, time:sleep, http:get/post/postJson + json:parse e HTTP 404/500 em try/catch)
│   ├── v11_demo.txr           # Demo v1.1 (módulo puro convert:toText/toNum/toBool, fn pura, let e try/catch)
│   ├── v12_demo.txr           # Demo v1.2 (map<K, V>, módulo map:, list<list<num>>, json: com map<text, V>, fn, let e RangeError)
│   ├── web_demo/              # Showcase Web 100% Browser v1.3.0 (app.txr + index.html, sem server.mjs, --target=web + trix dev)
│   ├── desktop_demo/          # Showcase Desktop Nativo v1.5.0 (app.txr + index.html, trix desktop + protocolo trix:// + window.trixDesktop)
│   ├── modal_demo/            # Showcase de Modal Nativo v1.6.0 (app.txr + index.html mínimo, 100% UI/CSS/eventos via módulo dom:)
│   └── task_manager/          # App CLI multi-arquivo (models.txr, storage.txr, main.txr — else if, list:removeAt, escopo fn pura e JSON)
├── dist/
│   └── calc.mjs               # Saída JS ESModule gerada pelo compilador
├── src/
│   ├── lib.rs                 # Expõe `Target` (`Node` | `Web`) e `pub mod codegen, dev_server, diagnostics, formatter, lexer, loader, parser, semantic`
│   ├── main.rs                # CLI v1.5.0: `build` (+ alias, `--target`), `run`, `dev` (`--port`), `lsp`, `desktop`, `check` (`--json`, `--target`), `fmt`, `--version`, `--help`
│   ├── dev_server.rs          # Servidor dev HTTP/1.1 + SSE live reload + watch de arquivos (zero deps, 6 testes unitários)
│   ├── diagnostics.rs         # Conversão `Span` -> `line:col` + formatação com arquivo e trecho `^~~~` (3 testes)
│   ├── formatter.rs           # Formatador determinístico e idempotente para `.txr` com validação sintática prévia (10 testes)
│   ├── lexer.rs               # Tokenização com Span em bytes UTF-8, `base_offset`, `import`, `try`/`catch`/`throw` + 14 testes unitários
│   ├── loader.rs              # Resolução de grafo de `import` (transitivo, diamante, ciclos), `SourceMap` e merge topológico
│   ├── parser/
│   │   ├── mod.rs
│   │   ├── ast.rs             # AST (`Stmt::TryCatch`, `Stmt::Throw`, `TopLevelItem::Import`, `VarType::Struct`, `StructDef`, `AccessStep`, etc.)
│   │   └── parser.rs          # Recursive descent parser com `try`/`catch`/`throw`, `import`, precedência explícita, `struct`, `.` encadeado e rejeição de `list<list<T>>`
│   ├── semantic/
│   │   ├── mod.rs             # `SemanticContext` (`json_parse_types`, `symbols`, `let_deps`) e `analyze()`
│   │   ├── symbols.rs         # `SymbolTable` (`vars`, `blocks`, `functions`, `structs` com detecção de ciclos via DFS 3-cores)
│   │   ├── type_checker.rs    # Verificação estática, `try`/`catch`/`throw`, Stdlib (`math:`, `text:`, `json:`, `file:`, `time:`, `http:`), structs, inferência de `[]` e `json:parse`, pureza/mutabilidade `list:`, retorno garantido, escopo local + `console:`
│   │   └── dependency.rs      # Grafo de dependências de `let` (proibindo `let` em `if`/`else`/`while`/`for`/`try`/`catch`) e detecção de ciclos via DFS
│   └── codegen/
│       ├── mod.rs
│       └── javascript.rs      # Emite ESModule único com `try`/`catch`/`throw`, `_default_*`, `state`, getters lazy, `_fn_*`, `_local_*`, `_active`, `_console`, `_list`, `_math`, `_text`, `_json`, `_file`, `_time` e `_http`
└── tests/
    ├── parser_tests.rs        # 22 testes de integração do parser
    ├── loader_tests.rs        # 6 testes de integração do loader multi-arquivo e SourceMap
    ├── semantic_tests.rs      # 48 testes de integração (tipos, símbolos, `list:removeAt`, escopo `fn` pura, `time:`/`http:`, `try`/`catch`/`throw`, Stdlib v0.6, structs, listas 1D, pureza/retorno `fn`, escopo local, módulos, ciclos `let`)
    ├── codegen_tests.rs       # 15 testes de integração do JS gerado
    ├── formatter_tests.rs     # 9 testes de integração do formatador e subcomandos da CLI (`--version`, `--help`, `check`, `build`, `fmt`)
    ├── diagnostics_v11_tests.rs # 5 testes de integração para códigos `E0xx`, hints cirúrgicos e `trix check --json`
    ├── convert_tests.rs       # 3 testes de integração para semântica, codegen e execução no Node.js de `convert:`
    ├── map_and_nested_tests.rs # 7 testes de integração para `map<K, V>`, `map:`, `list<list<T>>`, JSON e CLI `--json`
    ├── v13_target_dev_tests.rs # 7 testes de integração para tree-shaking, `--target=web` (ESM + E039) e `trix dev` E2E
    └── v16_dom_tests.rs       # 7 testes de integração para módulo nativo `dom:` (tipagem, E034, E039, tree-shaking e mock DOM no Node.js)
```

> **Nota de transferência:** ao copiar esta pasta para outro PC, **não é necessário copiar `target/`** (o Cargo recria tudo automaticamente).

---

## 4. Regras Arquiteturais Invioláveis (`v1.0.0`)

### Lexer (`src/lexer.rs`)
- `Lexer<'a>` trabalha diretamente sobre `&'a str`, avançando por `ch.len_utf8()`.
- `Span { start, end }` é sempre em **bytes UTF-8** (fatiável via `&src[span.start..span.end]`).
- `line` e `col` começam em `1` (`col` conta `char`).
- Comentários `<>` vão até o fim da linha e **não consomem `\n`** (preservam `TokenKind::Newline` e `line`/`col`).
- Strings usam aspas simples `'...'`:
  - Proibido `\n` literal dentro da string.
  - Escapes estritos aceitos: `\n`, `\t`, `\'`, `\\`. Qualquer outro escape ou escape incompleto gera `LexError`.
  - Strings não fechadas reportam linha/coluna de abertura e de EOF.
- Números IEEE 754 `f64`: rejeita `12.` (ponto sem dígito após) e `12.34.56` (múltiplos pontos), avançando antes de retornar erro para manter `Span` exato.
- Identificadores aceitam Unicode (`is_alphabetic() || '_'`, continuação `is_alphanumeric() || '_'`).
- As 32 palavras reservadas ASCII (incluindo `map` da `v1.2.0`, `try`/`catch`/`throw` da `v0.8`, `import` da `v0.7`, `struct` da `v0.5`, `list` da `v0.4` e `fn`/`return` da `v0.3`): `vars`, `num`, `text`, `char`, `bool`, `list`, `map`, `struct`, `let`, `attribute`, `if`, `then`, `else`, `end`, `or`, `and`, `not`, `while`, `for`, `in`, `break`, `continue`, `try`, `catch`, `throw`, `fn`, `return`, `import`, `load`, `kill`, `true`, `false`, além dos delimitadores/operadores especiais `[` `]` (listas/mapas e indexação), `.` (acesso a campo de `struct`), `..` (intervalo) e `->` (tipo de retorno de `fn`).

### Parser (`src/parser/`)
- Toda expressão retorna `Expr { kind: ExprKind, span: Span }`.
- Precedência: `or` < `and` < `not` (unário, associativo à direita) < comparação < `+`/`-` < `*`/`/`/`%` < unário `-` < primário.
- Loops `while (<cond>) ( ... )` e `for (<var> in <inicio>..<fim>) ( ... )` com `break` e `continue` (sem chaves `{}`).
- `parse_unary()` está integrado nos **dois lados** de `parse_factor()` (suporta `2 * -10`, `-v1`, `--x`).
- **Comparações encadeadas proibidas** (ex.: `a > b > c` ou `a or b == 0 == 1` geram `ParseError`).
- **Comparação distribuída estrita:** `Condition::Distributed { left, logic, right, op, value, span }` suporta exclusivamente `A (or|and) B <op> X`.
- **Interpolação de string sem `+`:** só gera `CallArg::Interpolated` quando há **2+ partes adjacentes** (`StringLit | Ident | LParen`). Um argumento único parentetizado como `(v1 * 2)` gera `CallArg::Expr`.
- **`if` multilinha e inline:** `parse_if` suporta tanto `if cond\n? then\n ... (else ...)? end` quanto `if cond then <stmt>` (necessário para `if hasError == true then kill:main()` em `examples/calc.txr`).
- `vars( ... )` e chamadas aceitam quebras de linha após `:`, `,` e `(`.
- **Blocos com parâmetros e escopo local (`v0.2`):** `nome(tipo: p1, tipo: p2)( ... )` é opcional e retrocompatível com `nome( ... )`; `vars(...)` dentro do corpo de bloco gera `Stmt::LocalVars`; `load:nome(arg1, arg2)` aceita lista opcional de expressões em `args` (com suporte a quebras de linha).
- **Funções puras e retorno (`v0.3`):** `fn nome( [tipo: p1, ...] ) -> tipoRetorno ( ... )` gera `TopLevelItem::FnDef(FnDef)`, `return <expr>` gera `Stmt::Return`, e `nome(args)` em posição de expressão gera `ExprKind::FnCall { name, args }` (compatível com `attribute:`, `let` e `console:printLine(...)` com ou sem interpolação).
- `parse_vars_block` clona o token retornado por `self.advance()` antes do `match` para evitar erro de borrow checker (`E0507`).

### Análise Semântica (`src/semantic/`)
- `SymbolTable::build` coleta `vars: HashMap<String, VarType>`, `blocks: HashMap<String, Vec<VarType>>` e `functions: HashMap<String, FnSig>`, rejeitando duplicatas e colisões de nome entre `vars`, `blocks` e `functions`.
- `type_checker.rs` aplica checagem estática **sem conversões implícitas**:
  - `console:read` → `text`, `readNum` → `num`, `readChar`/`readKey` → `char`, `readBool` → `bool`.
  - `check_call` recebe `expect_value: bool`: `console:print` e `console:printLine` são rejeitados se usados em posição de expressão (ex.: `attribute:t = console:printLine('hi')`).
  - Operadores de ordem (`<, <=, >, >=`) exigem `Num`. Igualdade (`==, !=`) exige tipos idênticos. Lógica (`and, or`) exige `Bool`.
- `dependency.rs` monta o grafo das fórmulas `let` (percorrendo também argumentos de `ExprKind::FnCall`), proíbe `let` dentro de `if`/`else` e loops (`while`/`for`), rejeita fórmulas `let` duplicadas para a mesma variável e detecta ciclos (diretos e indiretos) via DFS de 3 cores (`Unvisited`, `Visiting`, `Visited`).
- **Funções puras (`v0.3`):**
  - Pureza estrita dentro de `fn`: proíbe leitura/escrita de globais, `console:*`, `load:`, `kill:` e `let`; permite parâmetros (somente-leitura), `vars(...)` local (mutável, sem hoisting/shadowing), `if`/`else`, `while`, `for`, `break`, `continue`, `return` e chamadas a outras `fn` (recursão direta e indireta).
  - Retorno garantido (`stmts_always_return`): todo caminho de `fn` deve retornar valor do tipo exato `return_type`; `return` fora de `fn` é erro semântico.
- **Escopo local e parâmetros (`v0.2`):**
  - Parâmetros de bloco são somente-leitura (`attribute:` rejeitado); variáveis declaradas em `vars(...)` local são mutáveis via `attribute:` e só podem ser declaradas diretamente no corpo do bloco (proibido dentro de `if`/`while`/`for`).
  - Proibido shadowing de variáveis globais e colisões/duplicatas entre parâmetros, locais e variáveis de iteração `for`.
  - `let` não pode ter parâmetro/local como destino nem referenciá-los na expressão.
  - `load:nome(args)` valida aridade e tipo estrito de cada argumento contra `symbols.blocks[nome]`.
- `type_checker.rs` também rejeita `attribute:` em variáveis alvo de `let` ou variáveis de iteração do `for` (ambas somente-leitura), valida `while` estritamente `bool`, `for` com limites `num` sem shadowing de `vars`/parâmetro/local/loop externo e `break`/`continue` apenas dentro de loops.
- `SemanticContext` possui `#[derive(Debug)]` para permitir `unwrap_err()` nos testes.

### Codegen (`src/codegen/javascript.rs`)
- Emite `const state = { ... };` com chaves de variáveis ordenadas alfabeticamente (saída determinística).
- Fórmulas `let` são emitidas como getters lazy reativos (`get target() { return ...; }`), omitindo a chave do estado inicial.
- **Funções puras (`v0.3`):**
  - Emite `function _fn_nome(_local_p1, ...) { ... }` síncrona (sem `async`, sem `_active` e sem `_ctrl`); `FnCall` emite `_fn_nome(...)` e `Return` emite `return ...;`.
- **Blocos parametrizados, escopo local e `AbortController` (`v0.2` / `v0.3`):**
  - `_active = new Map()` mapeia `nome -> AbortController`; `_block_nome` cria `const _ctrl = new AbortController(); _active.set("nome", _ctrl);` e limpa no `finally` com `if (_active.get("nome") === _ctrl) _active.delete("nome");`.
  - Emite `async function _block_nome(_local_p1, _local_p2) { ... }` e `let _local_x = <default>;` para cada variável local (reiniciadas a cada chamada).
  - `attribute:` usa `var_ref(target, locals)` para emitir `_local_x = ...;` ou `state.x = ...;`.
  - `load:nome(args)` → `await _block_nome(args);` com guarda idempotente por nome `if (_active.has("nome")) return;` e checagem cooperativa `if (_ctrl.signal.aborted) return;` após `await` e no topo de loops `while`/`for`.
  - `kill:nome()` → `_active.get("nome")?.abort(); _active.delete("nome");` (+ ` return;` se for o bloco atual).
  - Leituras `_console.read*`/`readKey` dentro de blocos recebem `_ctrl.signal` e encerram a espera imediatamente quando abortadas.
- Runtime `_console` embutido:
  - Usa `import { createInterface } from "node:readline"` com fila de linhas (`_lineQueue` / `_lineWaiters`) em `_question()`.
  - **Motivo histórico importante:** `node:readline/promises` travava com `Warning: Detected unsettled top-level await` (exit code `13`) no Node.js v26.10.0 quando múltiplas linhas chegavam no mesmo chunk via stdin canalizado (piped). A fila resolve TTY interativo e stdin canalizado sem dependências externas.
  - `readKey()` em TTY pausa `_rl`, usa `setRawMode(true)` (tratando `\u0003` com `process.exit(0)` conforme `SPEC.md §6`) e chama `_rl.resume()` após restaurar `wasRaw`; sem TTY, lê a próxima linha da fila e retorna o primeiro caractere (`""` em EOF).
- `escape_template` escapa `\\`, `` ` ``, `${`, `\n` e `\t`.

---

## 5. Como Rodar e Validar no Outro PC

```bash
# 1. Rodar todos os testes (unitários + integração)
cargo test

# 2. Compilar o exemplo calc.txr para dist/calc.mjs
cargo run -- examples/calc.txr

# 3. Executar o JS gerado (Node.js ou Bun)
node dist/calc.mjs
# ou:
bun dist/calc.mjs
```

### Testes rápidos de regressão (stdin canalizado)
- Caminho feliz: enviar `10\n2\nk\n` → deve sair com código `0`, exibir `Result of 10 / 2 = 5`, `Press any key to exit...` e `You pressed: k`.
- Caminho de erro + `kill:main()`: enviar `10\n0\n` → deve sair com código `0`, exibir `Error: values cannot be 0.` e **não** exibir `Press any key to exit...`.

### Dica para Windows
Se o outro PC não tiver Visual Studio C++ Build Tools / `link.exe` / Windows SDK instalados, use o toolchain GNU autossuficiente (já inclui MinGW/linker):
```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
rustup default stable-x86_64-pc-windows-gnu
```

---

## 6. Débitos Técnicos / Pontos de Atenção Resolvidos

Todos os débitos técnicos da `v0.1` foram resolvidos em 25/12/2026:
1. ~~`attribute:` em alvo de `let`~~ — **resolvido** em `src/semantic/type_checker.rs` e `SPEC.md §3.1`.
2. ~~`let` duplicado / `let` dentro de `if`~~ — **resolvido** em `src/semantic/dependency.rs` e `SPEC.md §3.2`.
3. ~~Mensagens de erro semântico~~ — **resolvido** via `src/diagnostics.rs` (`linha:coluna` + trecho com `^~~~`), usado em `src/main.rs` para erros léxicos, sintáticos e semânticos.
4. ~~`kill:` de outro bloco sem cancelamento real~~ — **resolvido na `v0.3`** em `src/codegen/javascript.rs` e `SPEC.md §1` via `_active = new Map()` com `AbortController`, propagação de `_ctrl.signal` em `_console.read*`/`readKey` e checagem cooperativa após `await` e no topo de loops.
5. ~~CLI `trix run`~~ — **resolvido** em `src/main.rs` (`trix run <arquivo.txr> [saida.mjs]`, usa `node` com fallback para `bun`).
6. ~~`readKey` em TTY seguido de outra leitura~~ — **resolvido** em `src/codegen/javascript.rs` (`_rl.resume()` no `onData`).

---

## 7. Roadmap Sugerido (100% com apoio de IA)

| Versão | Escopo | Status / Estimativa |
| --- | --- | --- |
| **v0.2** | Loops (`while` / `for`), `not` e `%`, blocos com parâmetros e escopo local, travas `let` vs `attribute:`, erros com linha/coluna + trecho, `trix run` | **Concluída** |
| **v0.3** | Cancelamento real em `kill:` via `AbortController`, funções puras tipadas (`fn`/`return`/`->`) com recursão e retorno garantido | **Concluída** |
| **v0.4** | Listas tipadas 1D (`list<T>`), módulo nativo síncrono `list:`, indexação segura com `RangeError`, `for-in` sobre listas e `README.md` | **Concluída** |
| **v0.5** | Registros tipados (`struct`), acesso/atribuição de campos (`.`), fábricas `_default_*`, `list<Struct>`, `fn` pura e `let` reativo com structs | **Concluída** |
| **v0.6** | Stdlib básica (`math:`, `text:`, `json:` tipado com validação de schema, `file:` assíncrono com `AbortController`) e polish `list:` em caminhos mutáveis | **Concluída** |
| **v0.7** | Múltiplos arquivos `.txr` (`import` transitivo e diamante deduplicado, detecção de ciclos), `SourceMap` multi-arquivo e bundle único `.mjs` | **Concluída** |
| **v0.8** | Tratamento de erros tipado (`try`/`catch`/`throw`) em blocos e `fn` pura, integração cooperativa com `AbortController` e polish de `while` assíncrono | **Concluída** |
| **v0.9** | Módulos `time:` (`now`, `sleep` cancelável) e `http:` (`get`, `post`, `postJson` sobre `fetch` com `AbortController`) + polish de `throw` assíncrono | **Concluída** |
| **v1.0.0** | CLI oficial completa (`build`/`run`/`check`/`fmt`/`--version`/`--help`), formatador (`src/formatter.rs`), extensão VS Code (`editors/vscode/`), CI GitHub Actions e `CHANGELOG.md` | **Concluída** |
| **v1.0.1** | Encadeamento `else if`, `list:removeAt(xs, idx)`, isolamento de escopo em `fn` pura e refactor de `examples/task_manager/` | **Concluída** |
| **v1.1.0** | Diagnósticos estruturados (`E001`–`E038` + `hint:` cirúrgicos), `trix check --json`, módulo puro `convert:` (`toText`/`toNum`/`toBool`) e VS Code `1.1.0` | **Concluída** |
| **v1.2.0** | Mapas tipados `map<K, V>`, módulo nativo `map:`, coleções recursivas (`list<list<T>>`, `list<map<K, V>>`), `json:` com `map<text, V>` e VS Code `1.2.0` | **Concluída** |
| **v1.3.0** | Tree-shaking do runtime JS, `--target=web` (zero `node:*`, exports ESM, diagnóstico `E039`), servidor `trix dev` com SSE live reload e `examples/web_demo/` | **Concluída** |
| **v1.4.0** | Cargo workspace (`trix` raiz zero-dep), servidor LSP `trix-lsp` (`lsp-server`/`lsp-types`, `trix lsp`) e cliente LSP zero-dep na extensão VS Code `1.4.0` | **Concluída** |
| **v1.5.0** | Casca desktop nativa WebView `trix-desktop` (`tao` + `wry`, protocolo `trix://`, ponte IPC `window.trixDesktop`), `trix desktop` e `examples/desktop_demo/` | **Concluída** |
| **v1.6.0** | Módulo nativo `dom:` (12 ações de HTML, CSS e eventos canceláveis em `--target=web`), `examples/modal_demo/`, `trix-lsp` (11 módulos + auto-detecção de target) e VS Code `1.6.0` | **Concluída** |
| **v1.7+** | Interop JS/npm tipada, source maps JS e empacotamento nativo (`.AppImage`/`.msi`/`.dmg`) | **Próximos passos** |

---

## 8. Como a Próxima IA Deve Trabalhar Neste Projeto

1. **Leia `SPEC.md` antes de qualquer mudança** na gramática, tipos, operadores ou runtime.
2. **Atualize `SPEC.md` primeiro** ao desenhar novas features da `v0.2+`, mantendo as regras sem ambiguidade.
3. **Preserve `cargo test` 100% verde e sem warnings** após cada alteração.
4. **Adicione testes automatizados** (unitários/integração e, quando aplicável, execução real do `.mjs` gerado no Node.js ou Bun) para toda feature ou correção de bug.
5. **Priorize interoperabilidade com JS/npm** para acelerar a utilidade prática da linguagem sem reescrever o ecossistema do zero.
6. **Não adicione dependências externas desnecessárias** ao `Cargo.toml` no núcleo do compilador (a menos que seja realmente justificado, como `tower-lsp` para o LSP futuro).
7. **Siga o fluxo fixo de Git, versionamento e push** descrito na seção `§9` abaixo.

---

## 9. Fluxo Fixo de Git, Versionamento e GitHub

A IA deve gerenciar versionamento, commits e push para `origin main` (`https://github.com/F4R0F4/Trix.git`) como parte fixa do fluxo de trabalho:

1. **Gatilho:** sempre que uma feature, correção ou etapa estiver concluída e verificada (`cargo test` passando com **0 erros e 0 warnings**).
2. **Commit semântico:** executar `git add` apenas dos arquivos relevantes (respeitando `.gitignore`) e criar commit no padrão **Conventional Commits** (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`).
3. **Versionamento e tags:**
   - **Mudança menor / fix / docs:** apenas commit e `git push origin main`.
   - **Feature ou milestone fechada (ex.: `v0.4.0`, `v0.4.1`):** atualizar `version` no `Cargo.toml` (SemVer), atualizar `AI_CONTEXT.md`, commitar, criar tag anotada (`git tag -a vX.Y.Z -m "..."`) e rodar `git push origin main --tags`.
4. **Segurança:** nunca commitar se `cargo test` falhar, nunca usar `git push --force` e nunca sobrescrever histórico sem pedido explícito do usuário.
5. **Credenciais:** se `git push` falhar por falta de autenticação (sempre usar `GIT_TERMINAL_PROMPT=0` para evitar travamento interativo), avisar o usuário ao final com o commit/tag já prontos localmente.
