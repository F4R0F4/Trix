# Changelog

Todas as mudanças notáveis da linguagem **Trix** são documentadas neste arquivo.

O formato segue [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/) e este projeto adota [Semantic Versioning](https://semver.org/lang/pt-BR/).

## [1.9.0] - 2026-12-26

### Adicionado
- **Memória Linear WebAssembly para `list<num>` e `struct` escalar (`crates/trix-wasm/src/encoder.rs`, `compiler.rs`, `lib.rs`, `main.rs`):**
  - Encoder Wasm v1 estendido com emissão sob demanda das seções `Import` (2), `Memory` (5) e `Global` (6) e opcodes de memória/globais/inteiros (`DROP`, `GLOBAL_GET`/`SET`, `I32_LOAD`/`F64_LOAD`, `I32_STORE`/`F64_STORE`, `MEMORY_SIZE`/`GROW`, `I32_*`). Módulos puramente escalares continuam sem emitir `Import`/`Memory`/`Global`.
  - Análise de elegibilidade em ponto fixo suportando `list<num>` (`[]`, `[...]`, `list:len`, `list:push`, `xs[i]` leitura/escrita, `for (x in xs)`) e `struct` escalar (`num` 8B/8, `bool` 4B/4, `total_size` múltiplo de 8, construtores nomeados `Struct(k = v)` e padrão `Struct()`, acesso/mutação de campos), com invalidação segura de `u32_ranges` em `for (x in xs)`.
  - Allocator e runtime de memória linear sob demanda: import `env.oob () -> ()` lançando `RangeError`, `memory 0` (1 página inicial, exportada como `"memory"`), global `__heap_ptr = 16`, `__trix_alloc` (alinhado a 8B com `memory.grow` automático), `__trix_reset_heap`, `__trix_list_new`, `__trix_list_push` (`cap * 2`, mín. 4) e `__trix_list_get`/`__trix_list_set` com checagem estrita (`idx >= 0 && idx < len && idx == trunc(idx)`, senão `call env.oob; unreachable`).
- **Ponte JS ↔ Wasm no codegen JavaScript (`src/codegen/javascript.rs`):**
  - `CodegenOptions` estendido com `wasm_needs_oob_import`, `wasm_bridge_preamble` e `wasm_fn_wrappers` (com tree-shaking em `RuntimeUsage::scan`, emissão linha por linha via `CodeWriter` preservando linhas do Source Map v3 e `export` em `--target=web`).
  - Wrappers de marshaling (`_wasmDepth`, `_wasmWriteList`/`_wasmReadList`/`_wasmSyncList`, `_wasmWriteStruct_<N>`/`_wasmReadStruct_<N>`/`_wasmSyncStruct_<N>`) sempre lendo `new DataView(_wasmExports.memory.buffer)` fresco após chamadas Wasm, com sync-back de parâmetros mutáveis, preservação de identidade de retorno e reset de heap em `finally` quando `_wasmDepth === 0` — 100% compatível com Node.js, Bun e `--target=web` standalone (sem `Buffer.from` ou `node:*`).
- **Testes, benchmarks e documentação (`v1.9.0`):**
  - **11 novos testes** no workspace (**264/264 testes passando**, 0 erros, 0 warnings em `RUSTFLAGS="-D warnings"` e `cargo clippy --workspace --all-targets -- -D warnings`): `trix-lang` **196** (+2 testes da ponte JS ↔ Wasm + Source Map v3), `trix-lsp` **20**, `trix-desktop` **22**, `trix-wasm` **26** (+8 testes em `crates/trix-wasm/tests/wasm_memory_tests.rs` executados no Node.js **e** no Bun cobrindo `push` de 15.000 elementos/`memory.grow`, `for-in`, `struct` alinhado, 14 casos `RangeError`, reentrância + 500 chamadas em 1 página fixa, fallback transitivo, `--target=web` standalone + Source Map v3 e CLI `trix-wasm run`).
  - **4 benchmarks reais (`docs/BENCHMARKS.md`, `i5-1335U`, mediana de 5 execuções):** novo benchmark `particles` (`list<num>` + `struct Vec3`, checksum exato `106712642031` em Node.js e Bun, `.wasm` de `1.23 KB`), além de `fib(38)` (`243.96 ms` Node, `1.28×` vs JS puro), primos ≤ `200.000` (`30.10 ms` Bun `1.14×` / `52.06 ms` Node `1.09×` vs JS puro) e `ray3d` (`37.75 ms` / `529.8 FPS` Bun `1.91×` vs JS puro).
  - Versão alinhada para `1.9.0` nas 4 crates do workspace (`trix-lang`, `trix-lsp`, `trix-desktop`, `trix-wasm`) e documentação sincronizada (`SPEC.md`, `docs/BENCHMARKS.md`, `docs/REFERENCE.md`, `README.md`, `CHANGELOG.md`).

### Corrigido
- **Construtores padrão `Struct()` sem argumentos em `crates/trix-wasm/src/compiler.rs`:** reconhecidos como `ExprKind::FnCall { name, args: [] }` (além de `StructLit`) na elegibilidade, detecção de heap, inferência e emissão (`emit_struct_lit`).
- **Inicialização limpa de campos omitidos em `StructLit` (`crates/trix-wasm/src/compiler.rs`):** campos omitidos são zerados explicitamente na memória linear para evitar leitura de bytes residuais após `__trix_reset_heap()`.
- **Segurança de `for (x in xs)` durante realocação (`crates/trix-wasm/src/compiler.rs`):** `len` e `data_ptr` passam a ser relidos do header a cada iteração para evitar ponteiro obsoleto em caso de `list:push` / `memory.grow` dentro do laço.
- **Inspeção de seções em `encoder.rs`:** teste unitário `module_builder_emits_valid_header_and_sections` atualizado para inspecionar IDs de seção reais em vez de busca bruta de bytes.

## [1.8.2] - 2026-12-26

### Otimizado
- **Fast-paths seguros de `%` e loops numéricos no acelerador WebAssembly (`crates/trix-wasm/src/compiler.rs`, `encoder.rs`):**
  - Comparações `(a % b) == 0` e `(a % b) != 0` eliminam o ramo de preservação do sinal de `-0` (`f64.copysign`) quando descartado pela igualdade IEEE 754 (`-0 == +0`).
  - *Fast-paths* para divisores constantes finitos não-zero (incluindo multiplicação recíproca exata para potências de 2) e remoção do guard redundante `|b| == Infinity` quando o divisor é provado finito.
  - Análise `u32_ranges` emitindo instrução nativa `i32.rem_u` quando dividendo e divisor são provados inteiros `u32` (ex.: laços `for` numéricos com limites constantes).
  - *Constant folding* estritamente finito no compilador Wasm, preservando **100% de paridade `Object.is` com JavaScript** em `NaN`, `Infinity`, `-0`, negativos, decimais e `% 0`.
  - **Impacto medido (`docs/BENCHMARKS.md`, mediana de 5 execuções, `i5-1335U`):** em **primos ≤ `200.000`** (mesma assinatura da `v1.8.0`), `Trix --wasm` caiu **-17.4% no Bun** (`36.15 ms` → **`29.85 ms`**, superando Trix JS `30.49 ms` e JS puro `31.34 ms`) e **-15.9% no Node.js** (`65.50 ms` → **`55.11 ms`**), reduzindo o `.wasm` em **-9.5%** (`412 B` → `373 B`); em **`ray3d`** (`240 × 135 × 20` frames), **`31.42 ms` (`636.5 FPS`)** no Bun (`1.92×` vs JS puro) e **`57.84 ms` (`345.8 FPS`)** no Node.js (`1.33×` vs JS puro); em **`fib(38)`**, **`256.96 ms`** no Node.js (`1.21×` vs JS puro).

### Corrigido
- **Limpeza completa de lints `clippy` no workspace (`src/parser/mod.rs`, `src/semantic/type_checker.rs`):**
  - Corrigidos os 4 avisos restantes do `clippy` em `trix-lang` (`module_inception` e 3 `question_mark` em `check_convert_call`/`check_list_call`), alcançando **0 warnings** em `cargo clippy --workspace --all-targets -- -D warnings`.

### Adicionado
- **Testes e documentação (`v1.8.2`):**
  - **4 novos testes em `crates/trix-wasm`** (2 unitários + 2 integração) validando paridade `Object.is` em todos os casos de borda de `%` e inspecionando a emissão de bytecode Wasm (`i32.rem_u`, fast-paths) — total do workspace: **253/253 testes** (`trix-lang`: 194, `trix-lsp`: 20, `trix-desktop`: 22, `trix-wasm`: 17) com `RUSTFLAGS="-D warnings"` e `cargo clippy --workspace --all-targets -- -D warnings` (`0 warnings`).
  - Versão alinhada para `1.8.2` nas 4 crates do workspace (`trix-lang`, `trix-lsp`, `trix-desktop`, `trix-wasm`) e documentação sincronizada (`SPEC.md`, `docs/BENCHMARKS.md`, `docs/REFERENCE.md`, `README.md`, `CHANGELOG.md`).

## [1.8.0] - 2026-12-26

### Adicionado
- **Acelerador WebAssembly v1 Opt-in (`crates/trix-wasm/` + flag `--wasm`, `SPEC.md`):**
  - Novo crate **100% Rust zero-dep** (`trix-wasm`) no Cargo workspace (`members = [".", "crates/trix-lsp", "crates/trix-desktop", "crates/trix-wasm"]`), mantendo tanto `trix` quanto `trix-wasm` completamente livres de dependências externas.
  - Compilador WebAssembly v1 próprio (`crates/trix-wasm/src/wasm_emit.rs` + `eligibility.rs` + `glue.rs`) que identifica automaticamente funções puras `fn` 100% escalares (`num`/`bool`, suportando aritmética, `%`, comparações, operadores lógicos, `if`/`else`, `while`, `for` numérico, `break`/`continue`, recursão direta/mútua e `math:*` escalares) e gera `<saida>.wasm` nativo com fallback transparente para JS nas demais funções (`text`, `list`, `map`, `struct`, `try`/`throw`).
  - Integração ponta a ponta com `--wasm` em `trix build`, `trix run`, `trix dev` (servindo `.wasm` com `Content-Type: application/wasm` e `.mjs.map` com `application/json`), `trix desktop` e `trix package` (incluindo o artefato `.wasm` em `resources/dist/`).
  - Benchmarks reais (`docs/BENCHMARKS.md`, mediana de 5 execuções): no raytracer 3D **`ray3d` (`240 × 135 × 20` frames)**, `trix --wasm` no Bun alcança **`28.45 ms` (`703.0 FPS`)** — **2.06×** mais rápido que Trix JS (`58.53 ms`), **2.30×** mais rápido que JS puro (`65.39 ms`), superando **LuaJIT** e **Go**, com `.wasm` de apenas **2.61 KB** e build em **2.04 ms**; em `fib(38)` no Node.js, **1.24×–1.26×** de ganho (`260.69 ms` vs `323.87 ms` JS).
- **Otimizações no Codegen JS Padrão (`src/codegen/javascript.rs`):**
  - Chamadas `math:*` simples emitidas diretamente como `Math.floor`, `Math.ceil`, `Math.round`, `Math.abs`, `Math.sqrt`, `Math.min`, `Math.max`, `Math.pow`, `Math.sin`, `Math.cos`, `Math.tan`, `Math.log` (eliminando overhead do wrapper `_math` e permitindo tree-shaking ainda menor).
  - *Constant folding* de expressões aritméticas/lógicas literais em tempo de compilação.
- **Testes e documentação:**
  - **13 novos testes em `crates/trix-wasm`** (5 unitários + 8 integração executando `.wasm` real no Node.js) + 3 novos testes em `trix` — total do workspace: **249/249 testes** (`trix`: 194, `trix-lsp`: 20, `trix-desktop`: 22, `trix-wasm`: 13) com `RUSTFLAGS="-D warnings"` e `cargo clippy -p trix-wasm --all-targets --no-deps -- -D warnings` (0 warnings).
  - Versão alinhada para `1.8.0` nas 4 crates do workspace (`trix-lang`, `trix-lsp`, `trix-desktop`, `trix-wasm`) e documentação sincronizada (`docs/BENCHMARKS.md`, `README.md`, `docs/REFERENCE.md`, `SPEC.md`).

### Corrigido
- **Sinal de `-0` em operador `%` no emissor WebAssembly (`crates/trix-wasm/src/wasm_emit.rs`):** preservado via `f64.copysign(0.0, a)` garantindo paridade estrita com IEEE 754 / JavaScript (`-0 % 2 === -0`, `-4 % 2 === -0`).
- **Aliasing de scratch locals em `%` aninhado (`crates/trix-wasm/src/wasm_emit.rs`):** corrigido o reuso de locals temporários em expressões como `(a % b) % (c % d)`, evitando sobrescrita do dividendo/divisor externo durante a avaliação do lado direito.

## [1.7.1] - 2026-12-26

### Adicionado
- **Empacotamento Nativo de Aplicativos (`trix package` / `crates/trix-desktop/src/package.rs`, `src/main.rs`, `SPEC.md`):**
  - Novo subcomando `trix package <arquivo.txr> [--name "..."] [--title "..."] [--width 1024] [--height 720] [--out <dir>] [--target appimage|dir]` delegando para `trix-desktop --package ...` (mantendo o compilador `trix` raiz 100% zero-dep).
  - **Modo empacotado (standalone) em `trix-desktop` (`crates/trix-desktop/src/main.rs`):** ao iniciar sem argumentos, detecta automaticamente `trix-app.json` + `resources/` ao lado do executável ou em `../share/<slug>/` (layout AppDir/AppImage) e abre o app pré-compilado sem exigir `.txr` no pacote final.
  - **Alvo `--target dir` (portável):** gera `<out>/<slug>/` com executável `<slug>`, `trix-app.json`, `resources/` (`index.html`, `dist/<stem>.mjs`, `dist/<stem>.mjs.map`, CSS, módulos JS `extern`, assets estáticos — excluindo `.txr`, `.git/`, `target/`, `node_modules/` e o próprio `--out`) e ícone oficial TX (`trix-icon.png`).
  - **Alvo `--target appimage` (Linux):** monta `<out>/<slug>.AppDir/` completo (`AppRun` executável `0755`, `<slug>.desktop` com `Exec=`/`Icon=`/`StartupWMClass=`, `<slug>.png`, `.DirIcon`, `usr/bin/<slug>`, `usr/share/applications/<slug>.desktop`, `usr/share/icons/hicolor/256x256/apps/<slug>.png` e `usr/share/<slug>/{resources,trix-app.json}`), invocando `appimagetool` automaticamente quando disponível no `PATH` ou exibindo a instrução exata caso ausente.
  - **Pipeline CI/Release Multiplataforma (`.github/workflows/package.yml`):** matriz `ubuntu-latest` (`.AppImage`), `windows-latest` (`.msi` via WiX) e `macos-latest` (`.dmg`) disparada em tags `v*` e `workflow_dispatch`, anexando os instaladores automaticamente à GitHub Release.
  - **Testes e documentação:** 9 novos testes em `crates/trix-desktop` (total do workspace: **233/233 testes** com `RUSTFLAGS="-D warnings"`), `SPEC.md`, `docs/REFERENCE.md` e `README.md` atualizados para `v1.7.1`.

### Corrigido
- **Rebase de caminhos `extern` relativos e Source Maps no `trix-desktop` (`crates/trix-desktop/src/compiler.rs`):** `compile_entry` agora usa `generate_with_options` reescrevendo corretamente especificadores relativos `./` e `../` de módulos `extern` a partir do `.txr` de origem para `dist/<stem>.mjs` e emitindo `dist/<stem>.mjs.map`.

## [1.7.0] - 2026-12-25

### Adicionado
- **Interoperabilidade Tipada JS/npm com `extern` (`src/lexer.rs`, `src/parser/*`, `src/semantic/*`, `src/codegen/javascript.rs`, `src/formatter.rs`, `SPEC.md`):**
  - Novas palavras reservadas `extern` e `async` (**34 palavras reservadas**) com `as` contextual na declaração de topo `extern '<specifier>' as <alias> ( ... )`.
  - Declaração de funções síncronas (`fn nome(tipo: p) -> T`), assíncronas (`async fn nome(...) -> T`) e `void` (retorno omitido, rejeitado em expressão com `E031`).
  - Validação semântica completa: tipos de argumentos/retorno e rejeição de interpolação (`E031`), aridade ou função inexistente (`E037`), colisão de alias com stdlib/outro `extern` e função duplicada (`E030`), e pureza **`E034`** (`extern` proibido em `fn` pura e em `let`).
  - Compartilhamento multi-arquivo via `import` com reescrita automática de especificadores relativos (`./`, `../`) do arquivo `.txr` de origem para o diretório do bundle `.mjs` gerado (`import * as _ext_<alias> from '...';`), emitindo `await` + checagem cooperativa de `AbortController` para `async fn`.
  - Formatação determinística e idempotente de blocos `extern` em `trix fmt`.
- **Source Maps v3 em Rust Puro (`src/codegen/sourcemap.rs`, `src/codegen/javascript.rs`, `src/main.rs`, `src/dev_server.rs`):**
  - Codificador Source Map v3 **100% zero-dep** em Rust puro (Base64 VLQ, `version: 3`, `file`, `sources`, `sourcesContent`, `mappings`) integrado ao codegen via `GeneratedJs` / `CodegenOptions` / `generate_with_options`.
  - `trix build`, `trix run` e `trix dev` geram `<saida>.mjs.map` e anexam `//# sourceMappingURL=...` por padrão; `trix run` ativa automaticamente `node --enable-source-maps` para stack traces apontando para o arquivo `.txr` e linha originais.
  - Nova flag `--no-sourcemap` em `trix build`, `trix run` e `trix dev` para desativar a emissão de `.mjs.map` e `sourceMappingURL`.
- **LSP `trix-lsp` e Extensão VS Code `1.7.0` (`crates/trix-lsp/`, `editors/vscode/`):**
  - Suporte completo a `TopLevelItem::ExternBlock` em `trix-lsp`: `completion` após `<alias>:` (listando `fn` e `async fn` em ordem de declaração com assinaturas e snippets), `hover` sobre `<alias>` e `<alias>:<fn>`, e `go-to-definition` navegando até a declaração dentro do bloco `extern` (inclusive cross-file via `import`).
  - Extensão VS Code `1.7.0`: grammar TextMate atualizada com `extern`, `async` e `as` contextual em `extern '...' as alias` (mantendo `capabilities.untrustedWorkspaces` e `trix.lspPath` intactos).
- **Showcase, testes e documentação:**
  - Novo showcase [`examples/interop_demo/`](./examples/interop_demo/) (`helper.mjs` + `app.txr`) exercitando `extern` síncrono (`clamp`) e assíncrono (`fetchLabel`).
  - Nova suíte `tests/v17_extern_sourcemap_tests.rs` (8 testes cobrindo tipagem, colisões `E030`, pureza `E034`, `extern` cross-file, `fmt --check`, Source Map v3, `--no-sourcemap`, stack trace real com `node --enable-source-maps` apontando para `.txr:linha` e execução do `interop_demo`) + teste cross-file em `crates/trix-lsp/tests/lsp_integration_tests.rs` — total do workspace: **224/224 testes** (`trix`: 191, `trix-lsp`: 20, `trix-desktop`: 13) com `RUSTFLAGS="-D warnings"`.
  - Versão alinhada para `1.7.0` em todas as crates do workspace (`trix`, `trix-lsp`, `trix-desktop`), extensão VS Code (`1.7.0`) e documentação (`SPEC.md`, `docs/REFERENCE.md`, `README.md`, `AI_CONTEXT.md`).

## [1.6.0] - 2026-12-25

### Adicionado
- **Módulo nativo `dom:` na Stdlib (`src/semantic/type_checker.rs`, `src/codegen/javascript.rs`, `SPEC.md`):**
  - 12 ações tipadas para manipulação nativa de HTML, CSS e eventos em `--target=web` (`trix dev` e `trix desktop`):
    - **Síncronas `void`** (rejeitadas em expressão com `E031`): `dom:setHtml(sel, html)`, `dom:setText(sel, val)`, `dom:appendHtml(sel, html)`, `dom:appendCss(css)` (deduplicação automática de `<style>` no `<head>`), `dom:setCss(id, css)` (criação/atualização de `<style data-trix-css="...">`), `dom:remove(sel)`, `dom:setValue(sel, val)`, `dom:addClass(sel, cls)` e `dom:removeClass(sel, cls)`.
    - **Síncrona com retorno:** `dom:value(sel) -> text`.
    - **Assíncronas canceláveis via `AbortController`:** `dom:waitEvent(sel, ev) -> text` e `dom:waitClick(selectors: list<text>) -> text` (com limpeza automática de listeners via `AbortController` interno e integração nativa com `kill:`).
  - Interpolação de strings (`CallArg::Interpolated`) aceita nos argumentos de conteúdo/CSS de `setHtml`, `setText`, `appendHtml`, `appendCss` e `setCss`, rejeitada nos demais argumentos (`E037`).
  - Checagem de pureza `E034` (`dom:` proibido em `fn` pura e em fórmulas `let`) e validação bidirecional de alvo **`E039`** (`dom:*` rejeitado em `--target=node` com `hint:` orientando `--target=web`).
  - **Tree-shaking estrito (`RuntimeUsage::uses_dom`):** o helper `_dom` só é emitido quando `dom:` aparece na AST, mantendo zero imports `node:*`.
- **Showcase de Modal Nativo (`examples/modal_demo/`):**
  - `examples/modal_demo/index.html` mínimo (`color-scheme: dark`, `<div id="app"></div>` e `<script type="module" src="./dist/app.mjs"></script>`) + `examples/modal_demo/app.txr` construindo toda a interface, CSS base (`dom:appendCss`), tema dinâmico (`dom:setCss('accent', ...)` alternando `#E63946` ↔ `#06b6d4`), modal (`modalConfirmacao` com `dom:appendHtml`, `dom:waitClick`, `dom:remove` e `kill:modalConfirmacao()`) e loop de interação 100% em Trix.
- **LSP `trix-lsp` e Extensão VS Code `1.6.0` (`crates/trix-lsp/`, `editors/vscode/`):**
  - Catálogo da stdlib ampliado para **11 módulos** (incluindo todas as 12 ações de `dom:` com assinaturas, snippets e docs em `completion` e `hover`).
  - Auto-detecção de alvo em `trix-lsp` (`detect_analysis_target`): arquivos usando `dom:*` sem `file:*`/`console:read*` são analisados automaticamente como `Target::Web`, evitando falso-positivo `E039`.
  - Extensão VS Code `1.6.0`: grammar TextMate atualizada com `dom` em `#module-calls` e autocomplete local/LSP com todas as 12 ações de `dom:`.
- **Testes e documentação:**
  - Nova suíte `tests/v16_dom_tests.rs` (7 testes cobrindo tipagem das 12 ações, interpolações, `E031`, pureza `E034`, alvo `E039` via API e `check --json`, tree-shaking e execução real no Node.js com mock DOM incluindo dedup de CSS, `setCss`, `waitClick`/`waitEvent` e cancelamento via `kill:`).
  - Novos testes em `crates/trix-lsp` (`dom_hover_and_target_auto_detection` e `dom_module_completion_hover_and_zero_false_positive_e039`) — total do workspace: **198/198 testes** (`trix`: 166, `trix-lsp`: 19, `trix-desktop`: 13) com `RUSTFLAGS="-D warnings"`.
  - Versão alinhada para `1.6.0` em todas as crates do workspace (`trix`, `trix-lsp`, `trix-desktop`), extensão VS Code (`1.6.0`) e documentação (`SPEC.md`, `docs/REFERENCE.md`, `README.md`, `AI_CONTEXT.md`).

## [1.5.0] - 2026-12-25

### Adicionado
- **Casca Desktop Nativa `trix-desktop` (`crates/trix-desktop/`):**
  - Novo membro do Cargo workspace (`members = [".", "crates/trix-lsp", "crates/trix-desktop"]`), mantendo o compilador `trix` na raiz com **zero dependências externas**.
  - Compilação integrada em `--target=web` (`crates/trix-desktop/src/compiler.rs`) gerando `<dir>/dist/<stem>.mjs` diretamente via biblioteca `trix` antes de abrir a janela nativa (`tao` + `wry`).
  - Protocolo customizado `trix://localhost/...` (`crates/trix-desktop/src/protocol.rs`): serve `index.html`, `.mjs`, `.css`, `.json` e imagens diretamente do diretório do projeto sem abrir nenhuma porta TCP, com decodificação `%XX`, detecção de MIME types e proteção contra path traversal (`403 Forbidden`).
  - Ponte IPC segura `window.trixDesktop` (`crates/trix-desktop/src/ipc.rs`) injetada via `initialization_script`:
    - `window.trixDesktop.setTitle(title)` — atualiza o título da janela nativa.
    - `window.trixDesktop.close()` — encerra a janela e o event loop nativo.
    - `await window.trixDesktop.storageSave(key, value)` / `await window.trixDesktop.storageLoad(key)` — persistência local assíncrona baseada em Promises (`$XDG_DATA_HOME/trix-desktop` ou `$HOME/.local/share/trix-desktop`) com sanitização estrita de chave (`[A-Za-z0-9_-]`, até 64 chars) e escape seguro na avaliação JS.
  - CLI `trix-desktop <arquivo.txr> [--title "..."] [--width 1024] [--height 720]` (com DevTools em builds debug).
- **Subcomando `trix desktop` na CLI principal (`src/main.rs`):**
  - Novo subcomando `trix desktop <arquivo.txr> [--title "..."] [--width 1024] [--height 720]` que localiza `trix-desktop` ao lado do executável `trix` ou no `PATH`, unificando a resolução de binários auxiliares com `trix lsp`.
- **Showcase Desktop Nativo (`examples/desktop_demo/`):**
  - `examples/desktop_demo/app.txr` + `examples/desktop_demo/index.html` (dark minimalista `#E63946` + badge `TX`) exercitando `struct Note`, `map<text, Note>`, `fn` pura, `let` reativo, `convert:`, `json:stringify`/`parse`, `try`/`catch` e toda a API `window.trixDesktop` (`setTitle`, `storageSave`, `storageLoad`, `close`) com fallback gracioso para navegador (`trix dev`).
- **CI, testes e documentação:**
  - Pipeline CI (`.github/workflows/ci.yml`) atualizado com dependências GTK/WebKitGTK no Ubuntu (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libjavascriptcoregtk-4.1-dev`, `libsoup-3.0-dev`) e execução de `cargo test --workspace` / `cargo build --workspace`.
  - **11 novos testes em `crates/trix-desktop`** (protocolo `trix://`, path traversal, MIME types, parsing/sanitização/roundtrip IPC e compilação `--target=web`) — total do workspace: **187/187 testes** com `RUSTFLAGS="-D warnings"`.
  - Versão alinhada para `1.5.0` em todas as crates do workspace (`trix`, `trix-lsp`, `trix-desktop`) e documentação sincronizada (`SPEC.md`, `docs/REFERENCE.md`, `README.md`, `AI_CONTEXT.md`).

## [1.4.0] - 2026-12-25

### Adicionado
- **Cargo Workspace com `trix` raiz 100% zero-dep (`Cargo.toml`, `crates/trix-lsp/`):**
  - Repositório organizado como Cargo workspace com `[workspace] members = [".", "crates/trix-lsp"]`, mantendo o compilador `trix` na raiz com **zero dependências externas**.
  - `src/loader.rs` ganhou `load_program_with_overlays` (overlays em memória para arquivos abertos não salvos no editor) e `src/semantic/symbols.rs` passou a expor spans de declaração para símbolos (`vars`, `struct`, campos, `fn` e blocos).
  - Novo subcomando `trix lsp` (`src/main.rs`) que localiza `trix-lsp` ao lado do executável `trix` ou no `PATH` e faz `stdio` passthrough.
- **Language Server oficial `trix-lsp` (`crates/trix-lsp/`):**
  - Servidor LSP em Rust sobre `lsp-server` + `lsp-types` (síncrono, leve e sem `tokio`) comunicando via JSON-RPC 2.0 sobre `stdio`.
  - Diagnósticos em memória ao digitar (`didOpen`/`didChange`/`didSave`/`didClose`) com códigos `E0xx`, `hint:` e propagação/limpeza multi-arquivo (limpando diagnósticos obsoletos em arquivos importados com `diagnostics: []`).
  - `textDocument/hover` para variáveis globais/locais/`for`/`catch`, funções puras `fn`, blocos, `struct`s e campos (inclusive em caminhos encadeados como `users[0].name`).
  - `textDocument/definition` navegando entre múltiplos arquivos `.txr` importados.
  - `textDocument/completion` contextual com triggers `:` (10 módulos da stdlib + `attribute:`/`load:`/`kill:`) e `.` (campos de `struct`, com cache resiliente da última AST válida).
  - `textDocument/formatting` delegando diretamente para `trix::formatter` (sem nunca apagar o buffer em erro sintático).
  - Conversão precisa UTF-8 ↔ UTF-16 para linhas com acentos em português (`ção`, `áéí`) e emojis/pares substitutos (`crates/trix-lsp/src/position.rs`).
- **Extensão VS Code `1.4.0` com cliente LSP nativo (`editors/vscode/`):**
  - Cliente LSP JSON-RPC 2.0 **autocontido e zero-dep** sobre `stdio` em `editors/vscode/extension.js` (framing `Content-Length` em `Buffer` UTF-8 seguro para multi-byte, lifecycle completo `initialize`/`initialized`/`didOpen`/`didChange`/`didSave`/`didClose`/`shutdown`/`exit` e providers de `hover`, `definition`, `completion` e `formatting`).
  - Nova configuração `"trix.lspPath"` em `editors/vscode/package.json` (incluída em `capabilities.untrustedWorkspaces.restrictedConfigurations`), com resolução automática `<trix> lsp` → `trix-lsp` no `PATH` e **fallback automático e seguro** para `trix check --json` + `trix fmt --stdin` + autocomplete local embutido caso o LSP não esteja disponível.
- **Testes e documentação:**
  - **17 novos testes em `crates/trix-lsp`** (9 unitários + 8 testes de integração reais JSON-RPC via `stdio` em `crates/trix-lsp/tests/lsp_integration_tests.rs`, cobrindo lifecycle, diagnósticos em memória/multi-arquivo, `hover`, `definition`, `completion`, `formatting` e colunas UTF-16 com acentos em português) — total do workspace: **176/176 testes** com `RUSTFLAGS="-D warnings"`.
  - Documentação sincronizada para `v1.4.0` (`SPEC.md`, `docs/REFERENCE.md`, `README.md`, `AI_CONTEXT.md`, `editors/vscode/README.md`).

## [1.3.0] - 2026-12-25

### Adicionado
- **Tree-shaking do runtime JavaScript (`src/codegen/javascript.rs`):**
  - Análise estática `RuntimeUsage::scan` emite apenas os módulos auxiliares efetivamente usados (`_console`, `_list`, `_map`, `_math`, `_text`, `_json`, `_convert`, `_file`, `_time`, `_http`) e os imports `node:*` (`node:readline`, `node:process`, `node:fs/promises`) estritamente necessários.
  - Bundles só com `console:print`/`printLine` não carregam `node:readline`, `_rl`, `_question` nem `_console.close()`; bundles mínimos emitem zero helpers e zero imports `node:*`.
- **Alvo de compilação 100% Browser (`--target=web` em `src/lib.rs`, `src/semantic/*`, `src/codegen/javascript.rs`, `src/main.rs`):**
  - Suporte a `--target=node` (padrão) e `--target=web` em `trix build`, `trix <arquivo.txr>` e `trix check [--json]`.
  - Validação estática por alvo: `file:*` e `console:read*` (`read`, `readNum`, `readChar`, `readBool`, `readKey`) em `--target=web` emitem o diagnóstico estruturado **`E039`** com `hint:` acionável (texto e JSON).
  - Bundles `--target=web` emitem zero imports `node:*`, usam `console.log` para `console:print`/`printLine` e exportam automaticamente a API ESM: `export const load = { ... }`, `export const kill = { ... }` e `export { state, _fn_nome as nome }`.
- **Servidor de desenvolvimento com Live Reload (`src/dev_server.rs`, `trix dev`):**
  - Novo subcomando `trix dev <arquivo.txr> [--port <porta>]` (padrão `3000`, zero dependências externas) que compila continuamente com `--target=web` para `<dir>/dist/<stem>.mjs`, serve arquivos estáticos com proteção contra path traversal (`403 Forbidden`), injeta `<script>new EventSource('/__trix_events')...</script>` em `.html`, monitora `.txr` (incluindo imports) e `.html`/`.css` e permanece online durante erros de compilação recuperando automaticamente ao corrigir o arquivo.
- **Showcase Web 100% Browser (`examples/web_demo/`):**
  - `examples/web_demo/app.txr` + `examples/web_demo/index.html` (sem `server.mjs`) exercitando `struct`, `map<K, V>`, `fn` pura, `let` reativo, `convert:toNum`/`toBool`/`toText` e `try`/`catch`/`throw`, importando `{ state, load, kill, formatSummary }` direto de `./dist/app.mjs`.
- **Testes, VS Code e documentação:**
  - Nova suíte `tests/v13_target_dev_tests.rs` (7 testes cobrindo tree-shaking, `--target=web` ESM + `E039` e `trix dev` E2E) e 6 testes unitários em `src/dev_server.rs` (total: **159/159 testes**).
  - Extensão VS Code atualizada para `1.3.0` (`editors/vscode/package.json`) e documentação sincronizada (`SPEC.md`, `docs/REFERENCE.md`, `README.md`, `AI_CONTEXT.md`).

## [1.2.0] - 2026-12-25

### Adicionado
- **Mapas tipados `map<K, V>` (`src/lexer.rs`, `src/parser/*`, `src/semantic/*`, `src/codegen/javascript.rs`):**
  - Nova palavra reservada `map` (32 palavras reservadas), tipo `map<K, V>` com chaves primitivas (`num`, `text`, `char`, `bool`) e erro `E031` + `hint` para chaves não primitivas (`list`/`struct`/`map`).
  - Literais `map(k1 = v1, k2 = v2)` (com suporte a múltiplas linhas e vírgula final opcional) e `map()` vazio com inferência contextual (`E038` + `hint` sem contexto; `E011` + `hint` ao usar `:` no lugar de `=`; `E001` em `{}` sugerindo `map(...)`).
  - Indexação segura `m[k]` (lançando `RangeError` em chave ausente, capturável via `try`/`catch`) e escrita/mutação encadeada `attribute:byId[id].paid = true`, `attribute:byId[id].tags[0] = 'x'`.
- **Módulo nativo síncrono `map:` (`src/semantic/type_checker.rs`, `src/codegen/javascript.rs`):**
  - Operações puras (permitidas em blocos, `fn` e `let`): `map:len`, `map:has`, `map:getOr`, `map:keys`, `map:values`.
  - Operações mutadoras (suporte a caminhos mutáveis; bloqueadas em `let`, parâmetros e globais em `fn`): `map:set`, `map:remove` (stmt ou expr, retornando `bool`) e `map:clear`.
- **Coleções recursivas arbitrárias (`list<list<T>>`, `list<map<K, V>>`, `map<K, list<T>>`):**
  - Removida a restrição 1D em `list<T>`, com indexação/mutação encadeada (`matrix[i][j]`, `attribute:matrix[i][j] = 99`) e detecção recursiva de ciclos em `struct` (`E035`) atravessando `list` e `map`.
- **Suporte a `map<text, V>` e coleções aninhadas em `json:stringify` / `json:parse`:**
  - Serialização recursiva de `Map` para objeto JSON e validação/reconstrução em `new Map(...)` no `json:parse`, rejeitando estaticamente `map<K, V>` com `K != text` (`E031` + `hint`).
- **Extensão VS Code `1.2.0` (`editors/vscode/`):**
  - Highlight de `map` em `storage.type.trix` e `#module-calls`, autocomplete completo das 8 ações de `map:` e snippets `map` / `map-lit`.
- **Exemplo, testes e documentação:** novo demo `examples/v12_demo.txr`, suíte `tests/map_and_nested_tests.rs` (146 testes totais) e atualização de `SPEC.md`, `docs/REFERENCE.md`, `README.md` e `AI_CONTEXT.md`.

## [1.1.0] - 2026-12-25

### Adicionado
- **Diagnósticos estruturados com códigos `E0xx` e `hint:` cirúrgicos (`src/diagnostics.rs`, `src/lexer.rs`, `src/parser/parser.rs`, `src/loader.rs`, `src/semantic/*`, `src/formatter.rs`):**
  - Códigos padronizados por fase: léxico (`E001`–`E003`), parser (`E010`–`E012`), loader (`E020`–`E022`) e semântica (`E030`–`E038`).
  - Dicas cirúrgicas (`hint:`) para erros comuns (chaves `{}`/`:`/`;`, aspas duplas `"..."`, atribuição sem `attribute:`, literal de `struct` com `:`, `+` com `text`, divergências `num`/`text`/`bool` sugerindo `convert:*`, `vars`/`let` em escopo proibido, pureza de `fn`/`let` e ciclos).
- **Saída JSON estruturada na CLI (`trix check --json <arquivo.txr>`):**
  - Serialização JSON manual (zero dependências externas) em `stdout` com `{ ok, file, diagnostics: [{ code, file, line, column, message, hint }] }`, `exit 0`/`1`, sem poluir `stderr` (inclusive em `E020`).
- **Módulo puro e síncrono `convert:` (`src/semantic/type_checker.rs`, `src/codegen/javascript.rs`):**
  - `convert:toText(val)` (`num | bool | char | text -> text`), `convert:toNum(val)` (`text | bool -> num`, aceitando `,`/`.` e lançando `Error` em string vazia ou inválida) e `convert:toBool(val)` (`num | text -> bool`, aceitando `true/1/s/sim/y/yes` e `false/0/n/nao/não/no` e lançando `Error` em valor inválido).
  - Permitido em blocos, funções puras `fn` e fórmulas reativas `let`; erros de runtime capturáveis via `try`/`catch`.
- **Extensão VS Code `1.1.0` (`editors/vscode/`):**
  - `runCheck` atualizado para `trix check --json` com preenchimento de `diag.code` (`E0xx`), `hint` e fallback automático para `parseDiagnosticsOutput` caso o binário local seja `< 1.1.0`.
  - Autocomplete contextual para `convert:` (`toText`, `toNum`, `toBool`).
- **Exemplo e documentação:** novo demo `examples/v11_demo.txr` e atualização de `SPEC.md`, `docs/REFERENCE.md`, `README.md` e `AI_CONTEXT.md`.

## [1.0.1] - 2026-12-25

### Adicionado
- **Encadeamento `else if`:** suporte a `if ... then ... else if ... then ... else ... end` compartilhando um único `end` no parser (`src/parser/parser.rs`, desaçucarado em `Stmt::If` aninhado em `else_body` mantendo retrocompatibilidade total com `else\n  if ... end\nend`) e no formatador (`src/formatter.rs`, indentação determinística e idempotente).
- **`list:removeAt(xs, idx) -> T`:** operação síncrona mutadora no módulo `list:` (aceita como instrução ou expressão e em caminhos mutáveis de `struct`/lista), com validação de inteiro/limites e `RangeError` explícito em runtime (`_list.removeAt` em `src/codegen/javascript.rs`) e autocomplete na extensão VS Code (`editors/vscode/extension.js`).

### Alterado
- **Isolamento de escopo em funções puras `fn` (`src/semantic/type_checker.rs`):** como funções puras não enxergam `state.*`, parâmetros, `vars(...)` locais, variáveis de `for` e de `catch` dentro de `fn` não colidem mais com `vars(...)` globais (preservando erro de shadowing no escopo local da própria `fn` e em blocos impuros).
- **Exemplo `examples/task_manager/`:** menu refatorado com `else if`, nova opção `4) Remover` usando `list:removeAt` + persistência JSON (`5) Sair`), e parâmetro `targetId` em `findIndexById` (`models.txr`) exercitando o isolamento de escopo multi-arquivo.

## [1.0.0] - 2026-12-25

### Adicionado
- **Formatador oficial (`src/formatter.rs`):** formatação determinística e idempotente de código `.txr` com validação léxica/sintática prévia, indentação de 2 espaços, preservação integral de comentários `<>` e strings `'...'`, suporte a `) catch (err) (`, blocos parametrizados e `if` inline vs multilinha.
- **CLI completa (`src/main.rs`):**
  - `trix build <arquivo.txr> [saida.mjs]` (mantendo alias retrocompatível `trix <arquivo.txr> [saida.mjs]`)
  - `trix run <arquivo.txr> [saida.mjs]`
  - `trix check <arquivo.txr>` (validação sem emitir `.mjs`)
  - `trix fmt <arquivo.txr>`, `trix fmt --check <arquivo.txr>` e `trix fmt --stdin`
  - `trix --version` / `-V` e `trix --help` / `-h`
- **Extensão oficial para VS Code (`editors/vscode/`):** realce de sintaxe TextMate (`.txr`), configuração de linguagem, snippets, formatação sob demanda via `trix fmt --stdin`, autocomplete contextual para módulos (`:`) e diagnósticos multi-arquivo em tempo real via `trix check`.
- **Integração Contínua (`.github/workflows/ci.yml`):** pipeline GitHub Actions com Rust stable + Node.js 22 (`RUSTFLAGS="-D warnings" cargo test`, validação da extensão VS Code, `trix check` e execução de todos os demos no Node.js).
- **Documentação de release:** `CHANGELOG.md`, `SPEC.md §9` e atualização completa de `README.md` e `AI_CONTEXT.md`.

## [0.9.0] - 2026-12-25

### Adicionado
- **Módulo `time:` (impuro):** `time:now()` (síncrono, `() -> num`) e `time:sleep(ms)` (assíncrono com `AbortController` e `clearTimeout` no evento `abort`).
- **Módulo `http:` (assíncrono e impuro):** `http:get(url)`, `http:post(url, body)` (`text/plain; charset=utf-8`) e `http:postJson(url, body)` (`application/json`) usando `fetch` nativo com `{ signal: _ctrl.signal }` e erros `HTTP <status> <statusText>` capturáveis via `try`/`catch`.
- **Polish de `throw` assíncrono em blocos:** checagem cooperativa `if (_ctrl.signal.aborted) return;` antes de lançar quando a expressão contém chamada assíncrona.
- Exemplo completo `examples/v09_demo.txr`.

## [0.8.0] - 2026-12-25

### Adicionado
- **Tratamento de erros tipado (`try` / `catch` / `throw`):**
  - `throw <expr>` exigindo `text` (compila para `throw new Error(...)`).
  - `catch (err)` com variável local `err: text` somente-leitura e sem shadowing.
  - Suporte em blocos e funções puras `fn` (incluindo análise de retorno garantido `stmts_always_return`).
  - Proteção cooperativa com `AbortController` no `catch` de blocos (`if (_ctrl.signal.aborted) return;`).
- **Polish de `while` assíncrono:** checagem cooperativa de aborto logo após loops `while` com condição assíncrona em blocos.
- Exemplo completo `examples/v08_demo.txr`.

## [0.7.0] - 2026-12-25

### Adicionado
- **Módulos e múltiplos arquivos (`import`):**
  - Diretiva de topo `import './caminho.txr'` relativa ao arquivo atual.
  - Suporte a imports transitivos e grafos em diamante deduplicados por caminho canônico.
  - Detecção estática de ciclos entre arquivos e proibição de instruções executáveis de topo em arquivos importados.
  - Emissão em bundle único `.mjs` em ordem topológica.
- **Diagnósticos multi-arquivo (`SourceMap`):** erros léxicos, sintáticos e semânticos apontam `{arquivo}:{linha}:{coluna}` com trecho `^~~~`.
- Projeto exemplo multi-arquivo `examples/v07_multi/`.

## [0.6.0] - 2026-12-25

### Adicionado
- **Biblioteca Padrão (Stdlib):**
  - `math:` (síncrono e puro): `abs`, `floor`, `ceil`, `round`, `sqrt`, `min`, `max`, `pow`.
  - `text:` (síncrono e puro): `len`, `upper`, `lower`, `trim`, `contains`, `replace`, `split`, `join`.
  - `json:` (síncrono e puro, sem `any`): `stringify` e `parse` com inferência contextual e validação recursiva de schema em runtime (`TypeError`).
  - `file:` (assíncrono sobre `node:fs/promises` com `AbortController`): `read`, `write`, `append`, `exists`.
- **Polish `list:`:** suporte a mutações (`list:push`/`pop`/`clear` e `attribute:caminho[i] = ...`) em caminhos mutáveis de `struct`/lista.
- Exemplo completo `examples/v06_demo.txr`.

## [0.5.0] - 2026-12-25

### Adicionado
- **Registros tipados (`struct`):**
  - Declaração de topo `struct Nome( ... )` com detecção de definições cíclicas via DFS.
  - Construtores nomeados `Nome(campo = val)` e construtor padrão `Nome()` com fábricas `_default_Nome()`.
  - Acesso e escrita encadeados de campos (`.`), suporte a `list<Struct>`, uso em funções puras `fn` e fórmulas reativas `let`.
- Exemplo completo `examples/v05_demo.txr`.

## [0.4.0] - 2026-12-25

### Adicionado
- **Listas tipadas 1D (`list<T>`):** literais homogêneos `[...]`, inferência de `[]`, indexação segura com `RangeError` explícito em runtime.
- **Módulo nativo síncrono `list:`:** `len`, `push`, `pop`, `clear`, `slice`, `concat`.
- **Iteração `for (item in lista)`** com inferência de tipo e proteção contra shadowing.
- Documentação inicial em `README.md` e exemplo `examples/v04_demo.txr`.

## [0.3.0] - 2026-12-25

### Adicionado
- **Funções puras tipadas (`fn` / `return` / `->`):** funções síncronas com recursão direta/indireta, verificação estrita de pureza e checagem de retorno garantido, utilizáveis em expressões e fórmulas `let`.
- **Cancelamento real em `kill:` via `AbortController`:** `_active` mapeando blocos ativos, propagação de `_ctrl.signal` em leituras assíncronas e checagem cooperativa após `await` e em loops.
- **Recursos de `v0.2` consolidados:** operadores `not` e `%`, loops `while` e `for (i in a..b)` com `break`/`continue`, blocos parametrizados e `vars(...)` local, travas `let` vs `attribute:`, diagnósticos com `linha:coluna` + `^~~~` e subcomando `trix run`.
- Exemplos `examples/calc.txr`, `examples/v02_demo.txr` e `examples/v03_demo.txr`.
