# Contribuindo com a Trix

Obrigado por querer contribuir com a **Trix** (`.txr`)! Este guia resume a arquitetura, os pré-requisitos e o fluxo esperado para issues e pull requests.

## 1. Estrutura do Repositório (Cargo Workspace)

```text
.
├── Cargo.toml                 # Workspace + crate raiz `trix` (ZERO dependências externas)
├── src/                       # Loader, lexer, parser, semântica, codegen, formatter, dev_server, CLI
├── crates/
│   ├── trix-lsp/              # Servidor LSP síncrono (lsp-server + lsp-types, sem tokio)
│   └── trix-desktop/          # Casca desktop nativa (tao + wry, protocolo trix:// + IPC)
├── editors/vscode/            # Extensão VS Code (JS puro, ZERO dependências npm)
├── docs/                      # REFERENCE.md e BENCHMARKS.md
├── examples/                  # Demos e showcases (.txr)
└── tests/                     # Testes de integração da crate `trix`
```

> **Regra de ouro:** a crate raiz `trix` e a extensão `editors/vscode/` devem permanecer com **zero dependências externas**.

## 2. Pré-requisitos

- **Rust** stable (`rustc` / `cargo`)
- **Node.js 22+** (ou **Bun**) para rodar os testes de runtime dos bundles `.mjs`
- **Linux (`trix-desktop`):** headers de desenvolvimento GTK 3 e WebKitGTK 4.1:
  - Ubuntu/Debian: `sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libjavascriptcoregtk-4.1-dev libsoup-3.0-dev`
  - Arch/CachyOS: `webkit2gtk-4.1`, `gtk3`

## 3. Como Contribuir

### Reportando Bugs
Abra uma issue informando:
1. Versão (`trix --version`) e sistema operacional.
2. Trecho mínimo `.txr` que reproduz o problema.
3. Saída de `trix check --json <arquivo.txr>` (quando aplicável) e resultado esperado vs obtido.

### Sugerindo Recursos ou Alterando a Linguagem
1. **SPEC primeiro:** qualquer mudança de gramática, tipos, módulos da stdlib, targets ou CLI deve começar atualizando [SPEC.md](./SPEC.md).
2. Mantenha [docs/REFERENCE.md](./docs/REFERENCE.md), [README.md](./README.md) e [CHANGELOG.md](./CHANGELOG.md) alinhados.
3. Ao adicionar palavras reservadas ou módulos da stdlib, atualize também:
   - `crates/trix-lsp/src/completion.rs`
   - `editors/vscode/syntaxes/trix.tmLanguage.json`
   - `editors/vscode/extension.js` (fallback local)
   - `editors/vscode/snippets/trix.json` (se aplicável)
4. Na extensão VS Code, preserve sempre `capabilities.untrustedWorkspaces` em `editors/vscode/package.json` para que o plugin continue funcionando em *Restricted Mode*.

## 4. Checklist Antes do Pull Request

Rode na raiz do repositório e garanta **0 erros e 0 warnings**:

```bash
# Testes de todo o workspace (trix, trix-lsp, trix-desktop)
RUSTFLAGS="-D warnings" cargo test --workspace

# Validação da extensão VS Code
node --check editors/vscode/extension.js

# Formatação e checagem de exemplos alterados
cargo run --quiet -- fmt --check <arquivo.txr>
cargo run --quiet -- check --json <arquivo.txr>
# (para apps web/desktop/dom, adicione --target=web)
```

- Não inclua pastas `dist/`, arquivos `.vsix` ou arquivos temporários de teste no commit.
- Mantenha as alterações focadas e acompanhe novos recursos/correções com testes automatizados.

## 5. Padrão de Commits

Usamos **Conventional Commits**:

- `feat:` nova funcionalidade (ex.: `feat(dom): add dom:toggleClass helper`)
- `fix:` correção de bug (ex.: `fix(parser): report E011 on colon in map literal`)
- `docs:` documentação
- `refactor:` refatoração sem mudança de comportamento
- `test:` adição ou ajuste de testes
- `chore:` manutenção, build ou CI

## 6. Licença

Ao contribuir, você concorda que suas contribuições serão distribuídas sob a **[MIT License](./LICENSE)** (mantendo o aviso de copyright e créditos do projeto).
