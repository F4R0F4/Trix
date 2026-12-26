# Extensão VS Code para Trix (`trix-lang`)

Extensão leve e **zero dependências externas** para arquivos `.txr` no VS Code (`>= 1.85.0`). Repositório oficial: [github.com/F4R0F4/Trix](https://github.com/F4R0F4/Trix).

## Recursos

- **Language Server (LSP) integrado (`trix-lsp`):** cliente JSON-RPC 2.0 zero-dep sobre `stdio` com diagnósticos em memória (ao digitar, inclusive multi-arquivo), `hover` (tipos e assinaturas), `go-to-definition` entre arquivos `.txr`, autocomplete contextual (`:` para stdlib e `.` para campos de `struct`) e formatação.
- **Fallback automático:** caso `trix-lsp` não esteja instalado ou falhe ao inicializar, a extensão faz fallback seguro para `trix check --json`, `trix fmt --stdin` e autocomplete local embutido.
- **Syntax highlighting** para comentários `<>`, strings `'...'` (com escapes `\n`, `\t`, `\'`, `\\`), todas as 34 palavras reservadas da Trix v1.9.0 (incluindo `extern`, `async` e `as` contextual), chamadas `modulo:acao` (incluindo `dom:` e módulos `extern`), tipos, números e operadores (`->`, `..`, `==`, `!=`, `<=`, `>=`, `|`).
- **Interop, Web, Empacotamento & Depuração (`v1.9.0`):** suporte no `trix-lsp` para `extern` (completion após `<alias>:`, hover de assinaturas e go-to-definition cross-file), módulo nativo `dom:` (`--target=web`), Source Maps v3 (`.mjs.map`, desativável com `--no-sourcemap`) e empacotamento desktop nativo via `trix package`.
- **Acelerador WebAssembly (`--wasm` / `trix-wasm`):** compatível com `trix build|run|dev --wasm` (e CLI `trix-wasm`), acelerando funções `fn` puras escalares (`num`/`bool`) e também `list<num>` e `struct` escalar em memória linear WebAssembly (`memory`) com checagem estrita de `RangeError`, sem `Buffer.from`/`node:*` e preservando Source Maps v3.
- **Configuração de linguagem:** comentário de linha `<>`, pareamento e fechamento automático de `()`, `[]` e `''`.
- **Snippets:** `main`, `fn`, `struct`, `vars`, `map`, `map-lit`, `for`, `for-in`, `while`, `if` e `try`.

## Instalação local (symlink)

No Linux / macOS:

```bash
ln -s /caminho/absoluto/para/trix/editors/vscode ~/.vscode/extensions/trix-lang
```

Recarregue a janela do VS Code (`Developer: Reload Window`).

## Configuração do executável (`trix.executablePath` e `trix.lspPath`)

Por padrão, a extensão inicia o servidor LSP via `<trix.executablePath> lsp` (ou `trix-lsp` no `PATH`) e faz fallback automático para `trix check --json` / `trix fmt --stdin` caso não esteja disponível. Para apontar explicitamente para binários locais:

```json
{
  "trix.executablePath": "/caminho/absoluto/para/trix/target/release/trix",
  "trix.lspPath": "/caminho/absoluto/para/trix/target/release/trix-lsp"
}
```

Ou, se `trix` e `trix-lsp` já estiverem no `PATH` (via `cargo install --path .` e `cargo install --path crates/trix-lsp`; para WebAssembly instale também `cargo install --path crates/trix-wasm`):

```json
{
  "trix.executablePath": "trix",
  "trix.lspPath": ""
}
```

## Empacotar como `.vsix`

```bash
cd editors/vscode
npx @vscode/vsce package
```

O arquivo `trix-lang-1.9.0.vsix` gerado pode ser instalado via `code --install-extension trix-lang-1.9.0.vsix`.
