<p align="center">
  <img src="assets/trix-logo.png" alt="Trix Logo" width="120" />
</p>

# Trix (`.txr`)

[![crates.io](https://img.shields.io/crates/v/trix-lang.svg)](https://crates.io/crates/trix-lang)
[![VS Code Marketplace](https://img.shields.io/visual-studio-marketplace/v/f4r0f4.trix-lang?label=VS%20Code%20Marketplace)](https://marketplace.visualstudio.com/items?itemName=f4r0f4.trix-lang)
[![Open VSX](https://img.shields.io/open-vsx/v/f4r0f4/trix-lang?label=Open%20VSX)](https://open-vsx.org/extension/f4r0f4/trix-lang)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](./LICENSE)

**Trix** é uma linguagem de programação tipada estaticamente, de sintaxe legível e próxima da fala humana, que transpila para **JavaScript ESModules (`.mjs`)** (Node.js / Bun / navegador) por meio de um compilador escrito em **Rust** com **zero dependências externas**.

> **Referência rápida completa (`v1.9.0`):** consulte [docs/REFERENCE.md](./docs/REFERENCE.md) (tabelas, precedência, `--wasm` com memória linear para `list<num>` e `struct`, `extern`, Source Maps v3, stdlib incluindo `dom:`, CLI, `trix desktop`, `trix package`, `trix lsp`, `--target=web`, `trix dev` e guia anti-alucinação).

## Destaques da v1.9.0

- **Memória Linear WebAssembly para `list<num>` e `struct` escalar (`crates/trix-wasm` + `src/codegen/javascript.rs`):**
  - Funções puras `fn` usando **`list<num>`** (`[]`, `[...]`, `list:push`, `list:len`, `xs[i]`, `for (x in xs)`) e **`struct` escalar** (`num`/`bool`, construtores nomeados/padrão, leitura e escrita de campos) agora compilam diretamente para `.wasm` com bump allocator alinhado a 8 bytes, `memory.grow` automático, reset de heap por chamada de topo e paridade estrita de `RangeError` via import `env.oob`.
  - Ponte JS ↔ Wasm compatível com Node.js, Bun e `--target=web` standalone (Base64 + `DataView` fresco após chamadas Wasm, preservando Source Maps v3 exatos). Módulos puramente escalares permanecem sem `Import`/`Memory`/`Global`.
- **Qualidade e validação completa no workspace:**
  - **264/264 testes** passando (`trix-lang`: 196, `trix-lsp`: 20, `trix-desktop`: 22, `trix-wasm`: 26, incluindo 8 testes de memória linear executados no Node.js **e** no Bun), **0 warnings** em `RUSTFLAGS="-D warnings"` e `cargo clippy --workspace --all-targets -- -D warnings`.

## Destaques da v1.8.2

- **Otimização de `%` e loops numéricos no acelerador `--wasm` (`crates/trix-wasm`):**
  - *Fast-paths* seguros para `%` em comparações `a % b == 0` / `!= 0`, divisores constantes finitos (incluindo potências de 2), análise `u32_ranges` emitindo `i32.rem_u` nativo em loops `for` com limites inteiros provados e *constant folding* estritamente finito — mantendo **100% de paridade `Object.is` com JavaScript**.
  - Em **primos ≤ `200.000`** (mesma assinatura da `v1.8.0`), `Trix --wasm` ficou **-17.4% mais rápido no Bun** (`36.15 ms` → **`29.85 ms`**, superando Trix JS e JS puro) e **-15.9% mais rápido no Node.js** (`65.50 ms` → **`55.11 ms`**), com `.wasm` **9.5% menor** (`412 B` → `373 B`).
- **Qualidade de código 100% limpa no workspace:**
  - `cargo clippy --workspace --all-targets -- -D warnings` e `RUSTFLAGS="-D warnings" cargo test --workspace` passando com **0 warnings** e **253/253 testes** (`trix-lang`: 194, `trix-lsp`: 20, `trix-desktop`: 22, `trix-wasm`: 17).

## Destaques da v1.8.0

- **Acelerador WebAssembly v1 Opt-in (`crates/trix-wasm` + flag `--wasm`):**
  - Novo crate **100% Rust zero-dep** (`trix-wasm`) no Cargo workspace que compila automaticamente funções puras `fn` escalares (`num`/`bool`) para um módulo WebAssembly v1 enxuto (`<saida>.wasm`), mantendo fallback transparente para JS nas demais funções (`text`, `list`, `map`, `struct`, `try`/`throw`).
  - Integrado nativamente em `trix build --wasm`, `trix run --wasm`, `trix dev --wasm` (com MIME `application/wasm`), `trix desktop --wasm` e `trix package --wasm`.
  - No benchmark 3D **`ray3d` (`240 × 135 × 20` frames)**, `trix --wasm` no Bun atinge **`28.45 ms` (`703.0 FPS`)** — **2.06×** sobre Trix JS, **2.30×** sobre JS puro, superando **LuaJIT** e **Go** com build de apenas **2.04 ms** e `.wasm` de **2.61 KB**.
- **Otimizações no Codegen JS Padrão (`src/codegen/javascript.rs`):**
  - Emissão direta de `Math.floor`/`Math.sqrt`/`Math.abs`/`Math.min`/`Math.max`/etc. (eliminando overhead do wrapper `_math` em chamadas puras) e *constant folding* de expressões aritméticas literais.

## Destaques da v1.7.1

- **Empacotamento Nativo de Aplicativos (`trix package`):**
  - Gere aplicativos desktop distribuíveis autocontidos direto de qualquer projeto `.txr`: `trix package examples/modal_demo/app.txr --name "Trix Modal Demo" --target dir` (pasta portável) ou `--target appimage` (AppDir / `.AppImage` no Linux, com `AppRun`, `.desktop` e ícone oficial TX).
  - Modo standalone em `trix-desktop`: detecta `trix-app.json` + `resources/` automaticamente sem expor arquivos `.txr` no pacote final.
  - Workflow multiplataforma [`.github/workflows/package.yml`](./.github/workflows/package.yml) para empacotar `.AppImage` (Linux), `.msi` (Windows) e `.dmg` (macOS) automaticamente em tags `v*`.

## Destaques da v1.7.0

- **Interoperabilidade Tipada JS/npm (`extern`):**
  - Importe módulos ESM locais (`./helper.mjs`), `node:*` ou pacotes npm com contrato de tipos verificado em tempo de compilação: `extern './helper.mjs' as helper ( fn clamp(...) -> num, async fn fetchLabel(...) -> text )`.
  - Suporte a `fn` síncrona, `async fn` (com `await` + `AbortController`) e `void` opcional, compartilhamento cross-file via `import`, reescrita automática de caminhos relativos, checagem de pureza `E034` (`fn`/`let`), colisões `E030`, aridade `E037` e formatação idempotente em `trix fmt`.
  - Suporte completo no **`trix-lsp`** (`completion` após `<alias>:`, `hover` e `go-to-definition` cross-file) e na extensão **VS Code `1.7.0`** (highlight de `extern`, `async` e `as` contextual).
- **Source Maps v3 em Rust Puro (Zero Deps):**
  - `trix build`, `trix run` e `trix dev` emitem `<saida>.mjs.map` (Source Map v3 com VLQ) e `//# sourceMappingURL=...` por padrão (desativável via `--no-sourcemap`).
  - `trix run` executa automaticamente com `node --enable-source-maps`, exibindo stack traces apontando para o arquivo `.txr` e linha originais.
- **Showcase de Interoperabilidade (`examples/interop_demo/`):**
  - [`examples/interop_demo/app.txr`](./examples/interop_demo/app.txr) + [`examples/interop_demo/helper.mjs`](./examples/interop_demo/helper.mjs) demonstrando chamadas `extern` síncronas (`helper:clamp`) e assíncronas (`helper:fetchLabel`).

## Destaques da v1.6.0

- **Módulo Nativo `dom:` para Web e Desktop (`--target=web`):**
  - 12 ações tipadas para construir UIs, injetar CSS e aguardar eventos diretamente em `.txr` sem precisar escrever JavaScript manual: `dom:setHtml`, `dom:setText`, `dom:appendHtml`, `dom:appendCss` (com deduplicação automática de `<style>`), `dom:setCss` (estilos dinâmicos por chave `data-trix-css`), `dom:remove`, `dom:value`, `dom:setValue`, `dom:addClass`, `dom:removeClass`, `dom:waitEvent` e `dom:waitClick` (canceláveis via `kill:` / `AbortController`).
  - Tree-shaking estrito (`_dom` só é emitido quando usado), checagem de pureza `E034` (`fn`/`let`) e validação de alvo `E039` (`dom:*` rejeitado em `--target=node` com `hint:`).
  - Suporte completo no **`trix-lsp`** (11 módulos na stdlib, `completion`, `hover` e auto-detecção de `Target::Web` sem falso-positivo `E039`) e na extensão **VS Code `1.6.0`**.
- **Showcase de Modal Nativo (`examples/modal_demo/`):**
  - `index.html` mínimo (`<div id="app"></div>` + `<script type="module" src="./dist/app.mjs"></script>`) com 100% da interface, CSS base, alternância dinâmica de cor de destaque (`#E63946` ↔ `#06b6d4`) e modal interativo escritos em [`examples/modal_demo/app.txr`](./examples/modal_demo/app.txr).
- **Casca Desktop Nativa `trix-desktop` (`crates/trix-desktop/` + `trix desktop`):**
  - Novo membro do Cargo workspace (`members = [".", "crates/trix-lsp", "crates/trix-desktop"]`), mantendo o compilador `trix` na raiz com **zero dependências externas**.
  - Compila automaticamente o `.txr` em `--target=web` e abre uma janela nativa (`tao` + `wry`) servindo assets via protocolo customizado **`trix://localhost/...`** (zero portas TCP, MIME types, proteção contra path traversal `403`).
  - Ponte IPC **`window.trixDesktop`** pronta para uso em HTML/JS: `setTitle(title)`, `close()`, `await storageSave(key, value)` e `await storageLoad(key)` (persistência local segura com chaves `[A-Za-z0-9_-]`).
- **Showcase Desktop Nativo (`examples/desktop_demo/`):**
  - App de notas em Trix (`app.txr` + `index.html`) exercitando `struct Note`, `map<text, Note>`, `fn`, `let`, `convert:`, `json:stringify`/`parse`, `try`/`catch` e toda a API `window.trixDesktop` com fallback gracioso para `trix dev`.
- **Language Server `trix-lsp` (`crates/trix-lsp/`) e Extensão VS Code (`editors/vscode/`):**
  - Servidor LSP oficial (`trix lsp` / `trix-lsp`) com diagnósticos em memória multi-arquivo (`E0xx` + `hint:`), `hover`, `go-to-definition` entre arquivos `.txr`, `completion` contextual (`:` e `.`), `formatting` via `trix::formatter` e conversão UTF-8 ↔ UTF-16 exata.
  - Cliente JSON-RPC 2.0 nativo sobre `stdio` (zero dependências npm), configuração `trix.lspPath` e **fallback automático** para `trix check --json` + `trix fmt --stdin` + autocomplete embutido caso `trix-lsp` não esteja disponível.

- **Tree-shaking do runtime JS (`src/codegen/javascript.rs`):**
  - Emite apenas os módulos de runtime (`_console`, `_list`, `_map`, `_math`, `_text`, `_json`, `_convert`, `_file`, `_time`, `_http`) e imports `node:*` (`node:readline`, `node:process`, `node:fs/promises`) efetivamente usados pelo programa.
- **Compilação 100% Browser (`--target=web`):**
  - `trix build --target=web` e `trix check [--json] --target=web` geram bundles ESModule puros com **zero imports `node:*`** e exportam automaticamente `state` (com getters `let` reativos), `load.<bloco>(...)`, `kill.<bloco>()` e todas as funções puras `fn`.
  - Uso de `file:*` ou `console:read*` em `--target=web` é rejeitado estaticamente com o diagnóstico **`E039`** + `hint:`.
- **Servidor de desenvolvimento com Live Reload (`trix dev`):**
  - `trix dev <arquivo.txr> [--port <porta>]` (zero dependências externas) compila continuamente em `--target=web`, serve arquivos estáticos com proteção contra path traversal (`403`), injeta live reload via SSE (`/__trix_events`) em arquivos `.html` e mantém o servidor ativo mesmo durante erros de compilação.
- **Showcase 100% Browser (`examples/web_demo/`):**
  - Aplicação web interativa (`app.txr` + `index.html`, sem `server.mjs`) importando `{ state, load, kill, formatSummary }` diretamente de `./dist/app.mjs`.
- **Mapas tipados `map<K, V>`, módulo nativo `map:` e coleções recursivas (`list<list<T>>`, `list<map<K, V>>`, `map<K, list<T>>`):**
  - Nova palavra reservada `map` (32 reservadas), chaves primitivas (`num`, `text`, `char`, `bool`), literais `map(k = v)` / `map()`, indexação segura `m[k]` com `RangeError` em chave ausente, caminhos encadeados (`matrix[i][j]`, `byId[id].tags[0]`) e 8 ações síncronas em `map:` (`len`, `has`, `getOr`, `keys`, `values`, `set`, `remove`, `clear`).
  - `json:stringify` e `json:parse` suportam recursivamente `list<list<T>>` e `map<text, V>` (rejeitando `K != text` em tempo de compilação com `E031`).
  - Extensão VS Code `1.2.0` com highlight, snippets (`map`, `map-lit`) e autocomplete completo para `map:`.
- **Diagnósticos estruturados (`E001`–`E038` + `hint:` cirúrgicos) e `trix check --json`:**
  - Todos os erros léxicos, sintáticos, de loader e semânticos emitem código `E0xx` e dicas acionáveis (`hint:`), com suporte a `trix check --json <arquivo.txr>` (JSON estruturado puro em `stdout`, zero dependências externas) integrado à extensão VS Code.
- **Módulo puro e síncrono `convert:` (`toText`, `toNum`, `toBool`):**
  - Conversões explícitas seguras em blocos, `fn` puras e fórmulas `let`, com validação estrita em runtime (strings vazias ou inválidas lançam `Error` capturável via `try`/`catch`).
- **CLI oficial completa (`build`, `run`, `check`, `check --json`, `fmt`, `--version`, `--help`):**
  - `trix build <arquivo.txr> [saida.mjs]` (e alias retrocompatível `trix <arquivo.txr> [saida.mjs]`): compila projetos de arquivo único ou multi-arquivo em um único bundle `.mjs`.
  - `trix run <arquivo.txr> [saida.mjs]`: compila e executa o bundle com Node.js (fallback para Bun).
  - `trix check [--json] <arquivo.txr>`: valida sintaxe e semântica multi-arquivo sem gerar `.mjs` (texto ou JSON).
  - `trix fmt <arquivo.txr>` / `--check` / `--stdin`: formatador determinístico e idempotente que valida a sintaxe antes de formatar e preserva integralmente comentários `<>`.
- **Extensão oficial para VS Code (`editors/vscode/`):**
  - Realce de sintaxe (TextMate), configuração de linguagem (`<>`, `()`, `[]`, `''`), snippets, formatação via `trix fmt --stdin`, autocomplete contextual para módulos (`:`, incluindo `convert:`) e diagnósticos multi-arquivo via `trix check --json` (com `code` `E0xx`, `hint` e fallback automático para binários `< 1.1.0`).
- **CI automatizado (`.github/workflows/ci.yml`):**
  - GitHub Actions com Rust stable + Node.js 22 rodando `RUSTFLAGS="-D warnings" cargo test`, validação da extensão VS Code, `trix check` e regressão de todos os exemplos no Node.js.
- **Biblioteca Padrão (Stdlib) completa e tipada:**
  - **Síncronos e puros** (permitidos em blocos, `fn` e `let`): `list:`, `map:`, `math:`, `text:`, `json:` (sem `any`, com validação recursiva de schema em `json:parse` incluindo `map<text, V>`) e `convert:`.
  - **Impuros** (proibidos em `fn` e `let`, com `AbortController` nas operações assíncronas): `console:`, `file:` (`node:fs/promises`), `time:` (`time:now()` síncrono e `time:sleep(ms)` cancelável), `http:` (`http:get`/`post`/`postJson` sobre `fetch` nativo) e `dom:` (HTML, CSS e eventos nativos para `--target=web`).
- **Tratamento de erros (`try` / `catch` / `throw`):**
  - Captura segura e tipada (`err: text`) em blocos e funções puras `fn`, cobrindo `throw`, `RangeError` de `list:`, `TypeError`/`SyntaxError` de `json:parse`, falhas de `file:` e erros HTTP 4xx/5xx, com proteção cooperativa de `AbortController`.
- **Módulos multi-arquivo (`import`) e diagnósticos `SourceMap`:**
  - Imports transitivos e em diamante deduplicados por caminho canônico, detecção de ciclos, bundle único `.mjs` e diagnósticos precisos `{arquivo}:{linha}:{coluna}` + `^~~~`.
- **Registros tipados (`struct`), listas recursivas (`list<T>`), mapas (`map<K, V>`), reatividade nativa e funções puras (`fn`):**
  - Construtores nomeados e padrão, acesso/escrita encadeada de campos (`.`), `attribute:` imediato, `let (expressao = destino)` lazy/reativo com detecção de ciclos, blocos `nome( ... )` com `load:`/`kill:` (`AbortController`) e funções puras `fn`/`return` com recursão e retorno garantido.

## Instalação e Pacotes

| Pacote | Obrigatório? | O que faz | Instalação |
|---|---|---|---|
| **[`trix-lang`](https://crates.io/crates/trix-lang)** (binário `trix`) | **Sim (base)** | Compilador principal (`.txr` → `.mjs`), `trix run`, `trix build`, `trix check`, `trix fmt` e `trix dev`. Zero dependências externas. | `cargo install trix-lang` |
| **[`trix-lsp`](https://crates.io/crates/trix-lsp)** | Opcional (IDE) | Servidor Language Server Protocol (LSP) que dá autocomplete, hover, go-to-definition e diagnósticos em tempo real ao digitar no editor. | `cargo install trix-lsp` |
| **[`trix-desktop`](https://crates.io/crates/trix-desktop)** | Opcional (Desktop) | Casca desktop nativa com WebView (`tao` + `wry`) para rodar apps `.txr` em janela nativa via `trix desktop` e empacotar com `trix package` (no Linux requer `webkit2gtk-4.1` / `gtk3`). | `cargo install trix-desktop` |
| **[`trix-wasm`](https://crates.io/crates/trix-wasm)** | Opcional (Performance) | Acelerador WebAssembly v1 100% Rust zero-dep que compila funções puras `fn` escalares (`num`/`bool`) e com memória linear (`list<num>` e `struct` escalar) para `.wasm` ao usar `--wasm`. | `cargo install trix-wasm` |
| **Extensão VS Code (`f4r0f4.trix-lang`)** | Opcional (VS Code / Forks) | Syntax highlighting, ícone `.txr`, snippets, formatação e cliente LSP automático (usa `trix-lsp` se instalado, ou faz fallback para `trix`). | [VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=f4r0f4.trix-lang) · [Open VSX](https://open-vsx.org/extension/f4r0f4/trix-lang) |

**Qual instalar?**
- **Só compilar e rodar `.txr` (CLI / Web):** apenas `cargo install trix-lang`.
- **Programar no VS Code com experiência completa:** `trix-lang` + `trix-lsp` + extensão `f4r0f4.trix-lang`.
- **Criar apps desktop nativos (`trix desktop`):** adicionar `cargo install trix-desktop`.
- **Aceleração WebAssembly (`--wasm`):** adicionar `cargo install trix-wasm`.

### Requisitos

- [Rust](https://www.rust-lang.org/) (Edition 2021)
- [Node.js](https://nodejs.org/) (v18+ recomendado, ou [Bun](https://bun.sh/)) para executar os arquivos `.mjs` gerados

```bash
# Instalar direto do crates.io (instala o binário `trix` e os opcionais `trix-lsp` / `trix-desktop` / `trix-wasm`)
cargo install trix-lang
cargo install trix-lsp
cargo install trix-desktop
cargo install trix-wasm

# Ou compilar do código-fonte (workspace completo em modo release)
cargo build --workspace --release

# Executar toda a suíte de testes do workspace (com warnings como erro)
RUSTFLAGS="-D warnings" cargo test --workspace
```

## Uso da CLI

```bash
# Versão e ajuda
cargo run -- --version
cargo run -- --help

# Compilar (gera dist/<nome>.mjs por padrão; suporta --target=node | --target=web | --wasm | --no-sourcemap)
cargo run -- build examples/v07_multi/main.txr
cargo run -- build examples/calc.txr dist/meu_calc.mjs
cargo run -- build examples/web_demo/app.txr examples/web_demo/dist/app.mjs --target=web
cargo run -- build examples/v03_demo.txr dist/v03_demo.mjs --wasm
# Alias retrocompatível:
cargo run -- examples/calc.txr

# Servidor LSP via stdio (localiza trix-lsp ao lado de trix ou no PATH)
cargo run -- lsp

# Janela desktop nativa WebView (localiza trix-desktop ao lado de trix ou no PATH)
cargo run -- desktop examples/desktop_demo/app.txr --title "Trix Desktop Demo" --width 1024 --height 720

# Empacotar como aplicativo nativo distribuível (--target dir | --target appimage)
cargo run -- package examples/modal_demo/app.txr --name "Trix Modal Demo" --title "Trix Modal Demo" --out ./dist-pkg --target dir
cargo run -- package examples/modal_demo/app.txr --name "Trix Modal Demo" --title "Trix Modal Demo" --out ./dist-pkg --target appimage

# Servidor dev com --target=web e live reload (padrão: porta 3000; aceita --wasm)
cargo run -- dev examples/web_demo/app.txr --port 3000 --wasm

# Validar sem gerar .mjs (texto ou JSON estruturado, opcionalmente com --target=web)
cargo run -- check examples/v07_multi/main.txr
cargo run -- check --json --target=web examples/web_demo/app.txr
cargo run -- check --json examples/v11_demo.txr

# Formatar código
cargo run -- fmt examples/calc.txr
cargo run -- fmt --check examples/calc.txr
printf "main(\nconsole:printLine('ok')\n)\n" | cargo run -- fmt --stdin

# Compilar e executar imediatamente (usa node --enable-source-maps, com fallback para bun)
cargo run -- run examples/interop_demo/app.txr
cargo run -- run examples/v12_demo.txr
cargo run -- run examples/v11_demo.txr
cargo run -- run examples/v09_demo.txr
cargo run -- run examples/v08_demo.txr
cargo run -- run examples/v07_multi/main.txr
cargo run -- run examples/v06_demo.txr
cargo run -- run examples/v05_demo.txr
cargo run -- run examples/v04_demo.txr
cargo run -- run examples/v03_demo.txr
```

## Extensão VS Code

A extensão oficial **`f4r0f4.trix-lang`** está disponível no [VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=f4r0f4.trix-lang) (`ext install f4r0f4.trix-lang`), no [Open VSX](https://open-vsx.org/extension/f4r0f4/trix-lang) (Cursor, VSCodium, Windsurf e forks) e em [`editors/vscode/`](./editors/vscode/) com zero dependências npm e cliente LSP integrado. Consulte [`editors/vscode/README.md`](./editors/vscode/README.md) para instruções de instalação, configuração de `trix.executablePath` / `trix.lspPath` e empacotamento `.vsix`.

## Agent Skill (`skills/trix-lang/`)

A skill oficial [`skills/trix-lang/SKILL.md`](./skills/trix-lang/SKILL.md) (padrão aberto **Agent Skills**) ensina assistentes de IA (Antigravity, Claude Code, Cursor, Codex, etc.) a escrever, validar (`trix check --json`) e formatar (`trix fmt`) código `.txr` v1.7.0 sem alucinar sintaxe:

```bash
mkdir -p ~/.agents/skills/trix-lang
cp skills/trix-lang/SKILL.md ~/.agents/skills/trix-lang/SKILL.md
```

## Exemplo Rápido (`time:` / `http:` / `try` / `catch`)

```trix
struct ApiReply(
  bool: ok
  text: echo
)

main(
  vars(
    num: t0
    text: raw
    ApiReply: reply
  )
  attribute:t0 = time:now()
  time:sleep(10)
  try (
    attribute:raw = http:postJson('http://127.0.0.1:8080/api', '{"ok":true,"echo":"trix"}')
    attribute:reply = json:parse(raw)
    console:printLine('ok=' (reply.ok) ', echo=' (reply.echo) ', elapsed=' (time:now() - t0))
  ) catch (err) (
    console:printLine('HTTP error: ' err)
  )
)

load:main()
```

## Showcase de Modal Nativo (`examples/modal_demo/`)

Aplicação web/desktop escrita **100% em Trix** com o módulo nativo `dom:` (`examples/modal_demo/index.html` contém apenas `<div id="app"></div>` e o `<script type="module">`):

- [`examples/modal_demo/app.txr`](./examples/modal_demo/app.txr) — CSS base com `dom:appendCss`, tema dinâmico com `dom:setCss('accent', ...)` (`#E63946` ↔ `#06b6d4`), UI via `dom:setHtml`/`dom:setText`, modal `modalConfirmacao` com `dom:appendHtml` + `dom:waitClick` + `dom:remove` + `kill:modalConfirmacao()` e loop de eventos em `main`
- [`examples/modal_demo/index.html`](./examples/modal_demo/index.html) — casca HTML mínima

```bash
trix check --json --target=web examples/modal_demo/app.txr
trix dev examples/modal_demo/app.txr --port 3000
# ou como app desktop nativo:
trix desktop examples/modal_demo/app.txr --title "Trix Modal Nativo" --width 720 --height 540
```

## Showcase Desktop Nativo (`examples/desktop_demo/`)

Aplicação desktop nativa sem Electron e sem servidor TCP: `trix desktop` compila `app.txr` em `--target=web`, serve `index.html` e `./dist/app.mjs` via protocolo `trix://localhost/...` e injeta a ponte IPC `window.trixDesktop` (`setTitle`, `storageSave`, `storageLoad`, `close`), com fallback gracioso caso aberta no navegador via `trix dev`:

- [`examples/desktop_demo/app.txr`](./examples/desktop_demo/app.txr) — `struct Note`, `map<text, Note>`, `fn` pura, `let` reativo, `convert:`, `json:stringify`/`parse` e `try`/`catch`
- [`examples/desktop_demo/index.html`](./examples/desktop_demo/index.html) — interface dark minimalista integrando `./dist/app.mjs` com `window.trixDesktop`

```bash
trix check --json --target=web examples/desktop_demo/app.txr
trix desktop examples/desktop_demo/app.txr --title "Trix Desktop Demo" --width 1024 --height 720
```

## Showcase Web 100% Browser (`examples/web_demo/`)

Aplicação web interativa sem `server.mjs` nem bundler externo: `index.html` importa `{ state, load, kill, formatSummary }` diretamente do ESModule `./dist/app.mjs` compilado com `--target=web` (exercitando `struct`, `map<K, V>`, `fn` pura, `let` reativo, `convert:toNum`/`toBool`/`toText` e `try`/`catch`/`throw`):

- [`examples/web_demo/app.txr`](./examples/web_demo/app.txr) — lógica, estado reativo e validações tipadas em Trix
- [`examples/web_demo/index.html`](./examples/web_demo/index.html) — interface dark minimalista consumindo `./dist/app.mjs`

```bash
trix check --json --target=web examples/web_demo/app.txr
trix dev examples/web_demo/app.txr --port 3000
```

## Showcase: Gerenciador de Tarefas CLI (`examples/task_manager/`)

Aplicação real multi-arquivo escrita 100% em Trix combinando `import`, `struct Task`, `list<Task>`, funções puras com `throw`, persistência JSON (`file:` + `json:` + `try`/`catch`), fórmulas reativas `let` (`totalTasks`, `doneTasks`, `pendingTasks`) e menu interativo com `while` e `load:`/`kill:`:

- [`models.txr`](./examples/task_manager/models.txr) — `struct Task` e funções puras (`validateTitle`, `countDone`, `countPending`, `nextTaskId`, `findIndexById`, `formatBadge`)
- [`storage.txr`](./examples/task_manager/storage.txr) — leitura e gravação segura em disco (JSON)
- [`main.txr`](./examples/task_manager/main.txr) — fórmulas reativas `let` e menu interativo

```bash
trix check examples/task_manager/main.txr
trix run examples/task_manager/main.txr
```

## Performance / Benchmarks

Microbenchmarks de CPU executados localmente (`i5-1335U`, mediana de 5 execuções na `v1.9.0`):

- **Acelerador WebAssembly (`--wasm`):**
  - Em **`ray3d` (`240 × 135 × 20` frames)**: `Trix --wasm` no Bun alcança **`37.75 ms` (`529.8 FPS`)** (**1.83×** sobre Trix JS, **1.91×** sobre JS puro) e no Node.js **`75.27 ms` (`265.7 FPS`)** (**1.28×** sobre Trix JS, **1.31×** sobre JS puro), com `.wasm` de **2.60 KB** e build em **2.49 ms**.
  - Em **primos ≤ `200.000`**: **`30.10 ms`** no Bun (**1.14×** vs JS puro) e **`52.06 ms`** no Node.js (**1.21×** vs Trix JS, **1.09×** vs JS puro).
  - Em **`fib(38)`**: **`243.96 ms`** no Node.js (**1.28×** sobre Trix JS e JS puro) e **`207.34 ms`** no Bun (**1.06×** sobre Trix JS).
  - Em **`particles` (`list<num>` + `struct Vec3`, novo na `v1.9.0`)**: execução 100% em memória linear Wasm (`.wasm` de **1.23 KB**, `.mjs` **2.79 KB** vs `3.56 KB` JS opt) com **checksum exato idêntico (`106712642031`)** em Node.js e Bun (`47.85 ms` Bun / `108.59 ms` Node.js).
- **Zero overhead sobre JS puro (e mais rápida com codegen otimizado):** chamadas diretas `Math.*`, *constant folding* e tree-shaking do runtime (`v1.3.0`–`v1.9.0`).
- **Build instantâneo:** **1.00–2.49 ms** pelo compilador Rust (vs `190 ms` GCC, `317 ms` `rustc`, `2990 ms` Go).

| Alvo / Runtime | `particles` (ms) | `ray3d` (ms) | `ray3d` FPS | `primes` (ms) | `fib(38)` (ms) | Build (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **47.85** | **37.75** | **529.8** | **30.10** | **207.34** | **1.77–2.49** |
| Trix (JS opt, Bun 1.4.5) | 42.36 | 68.99 | 289.9 | 31.95 | 219.73 | 1.00–1.79 |
| JS puro (Bun 1.4.5) | 38.08 | 72.05 | 277.6 | 34.25 | 209.97 | — |
| **Trix (`--wasm`, Node.js v26.15.0)** | **108.59** | **75.27** | **265.7** | **52.06** | **243.96** | **1.77–2.49** |
| Trix (JS opt, Node.js v26.15.0) | 76.58 | 96.59 | 207.1 | 62.87 | 311.31 | 1.00–1.79 |
| JS puro (Node.js v26.15.0) | 57.29 | 98.85 | 202.3 | 56.77 | 312.40 | — |

> *Microbenchmarks de CPU em máquina local; não representam cargas de I/O ou uso real completo.* Tabelas completas (`particles`, `fib(38)`, primos ≤ `200.000`, `ray3d`, tamanhos `.wasm`/`.mjs` e comparativo amplo com 13 alvos incluindo C, C++, Rust, Go, LuaJIT e Python) em **[docs/BENCHMARKS.md](./docs/BENCHMARKS.md)**.

## Documentação e Exemplos

- **Referência rápida da linguagem (`v1.9.0`):** [docs/REFERENCE.md](./docs/REFERENCE.md)
- **Benchmarks de velocidade:** [docs/BENCHMARKS.md](./docs/BENCHMARKS.md)
- **Especificação oficial da linguagem:** [SPEC.md](./SPEC.md)
- **Histórico de versões:** [CHANGELOG.md](./CHANGELOG.md)
- **Guia de contribuição:** [CONTRIBUTING.md](./CONTRIBUTING.md)
- **Extensão VS Code:** [editors/vscode/README.md](./editors/vscode/README.md)
- **Exemplos prontos:** [examples/](./examples/)
  - [examples/modal_demo/](./examples/modal_demo/) — Showcase de Modal Nativo (`dom:appendCss`, `dom:setCss`, `dom:setHtml`, `dom:appendHtml`, `dom:setText`, `dom:waitClick`, `dom:remove` e `kill:`; roda em `trix dev` e `trix desktop`)
  - [examples/desktop_demo/](./examples/desktop_demo/) — Showcase Desktop Nativo WebView (`trix desktop`, protocolo `trix://`, ponte IPC `window.trixDesktop`, `struct Note`, `map<text, Note>`, `json:`, `convert:`, `let` e `try`/`catch`)
  - [examples/web_demo/](./examples/web_demo/) — Showcase Web 100% Browser (`--target=web` + `trix dev`, `struct`, `map<K, V>`, `fn`, `let`, `convert:` e `try`/`catch`/`throw` sem `server.mjs`)
  - [examples/v12_demo.txr](./examples/v12_demo.txr) — mapas tipados `map<K, V>`, módulo `map:`, matriz `list<list<num>>`, roundtrip `json:` com `map<text, Expense>`, `fn` pura, `let` reativo e `RangeError` via `try`/`catch`
  - [examples/v11_demo.txr](./examples/v11_demo.txr) — módulo puro `convert:` (`toText`, `toNum`, `toBool`), uso em `fn` pura, fórmula `let` e captura de erros de conversão via `try`/`catch`
  - [examples/task_manager/main.txr](./examples/task_manager/main.txr) — Gerenciador de Tarefas CLI multi-arquivo (`struct`, `list<Task>`, `fn` puras, `file:` + `json:`, `try`/`catch`, `let` reativo e menu interativo)
  - [examples/v09_demo.txr](./examples/v09_demo.txr) — módulos `time:` e `http:` (`time:now`, `time:sleep`, `http:get`, `http:post`, `http:postJson` + `json:parse` em `struct` e captura de HTTP 404/500 via `try`/`catch`)
  - [examples/v08_demo.txr](./examples/v08_demo.txr) — tratamento de erros (`try`/`catch`/`throw`) capturando erro customizado em `fn`, `RangeError` de `list:`, `TypeError` de `json:parse` e falha de `file:read`
  - [examples/v07_multi/main.txr](./examples/v07_multi/main.txr) — projeto multi-arquivo (`import` transitivo, diamante deduplicado, `struct`, `fn`, bloco nomeado e `vars` compartilhados em bundle único `.mjs`)
  - [examples/v06_demo.txr](./examples/v06_demo.txr) — Stdlib (`math:`, `text:`, `json:`, `file:`) e mutação de `list:` em caminhos de `struct`
  - [examples/v05_demo.txr](./examples/v05_demo.txr) — registros tipados (`struct`), acesso/mutação de campos, `list<Struct>`, `fn` pura e `let` reativo
  - [examples/v04_demo.txr](./examples/v04_demo.txr) — listas tipadas 1D (`list<T>`), módulo `list:`, `for-in` e `fn` com listas
  - [examples/v03_demo.txr](./examples/v03_demo.txr) — funções puras/recursivas (`fn`), `fn` em `let` e cancelamento com `AbortController`
  - [examples/v02_demo.txr](./examples/v02_demo.txr) — `not`, `%`, `while`, `for`, `break`/`continue`, parâmetros e `vars` local
  - [examples/calc.txr](./examples/calc.txr) — entrada interativa, condição distribuída, fórmula `let`, `kill:main()` e `console:readKey()`

## Licença

Distribuído sob a **MIT License** — consulte [LICENSE](./LICENSE). Cópias e trabalhos derivados devem manter o aviso de copyright e os créditos a **Arthur Costa Lavarini (F4R0F4)**.
