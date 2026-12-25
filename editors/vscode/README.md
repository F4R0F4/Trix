# Extensão VS Code para Trix (`trix-lang`)

Extensão leve e **zero dependências externas** para arquivos `.txr` no VS Code (`>= 1.85.0`).

## Recursos

- **Syntax highlighting** para comentários `<>`, strings `'...'` (com escapes `\n`, `\t`, `\'`, `\\`), todas as 31 palavras reservadas da Trix v1.0.0, chamadas `modulo:acao`, tipos, números e operadores (`->`, `..`, `==`, `!=`, `<=`, `>=`, `|`).
- **Configuração de linguagem:** comentário de linha `<>`, pareamento e fechamento automático de `()`, `[]` e `''`.
- **Snippets:** `main`, `fn`, `struct`, `vars`, `for`, `for-in`, `while`, `if` e `try`.
- **Auto-complete da Stdlib (`:`):** sugestões com assinaturas e documentação para `console:`, `list:`, `math:`, `text:`, `json:`, `file:`, `time:`, `http:`, além de `attribute:`, `load:` e `kill:`.
- **Auto-formatação:** integra `trix fmt --stdin` (em caso de erro sintático ou falha do compilador, o buffer aberto nunca é apagado).
- **Diagnósticos em vermelho:** executa `trix check <arquivo>` ao abrir e salvar arquivos `.txr`, exibindo erros multi-arquivo inclusive em arquivos importados.

## Instalação local (symlink)

No Linux / macOS:

```bash
ln -s /caminho/absoluto/para/trix/editors/vscode ~/.vscode/extensions/trix-lang
```

Recarregue a janela do VS Code (`Developer: Reload Window`).

## Configuração do executável (`trix.executablePath`)

Por padrão, a extensão executa `trix` a partir do `PATH`. Para apontar para um binário local compilado com Cargo, adicione ao `settings.json` do VS Code:

```json
{
  "trix.executablePath": "/caminho/absoluto/para/trix/target/release/trix"
}
```

Ou, se `trix` já estiver instalado no `PATH` (por exemplo via `cargo install --path .`):

```json
{
  "trix.executablePath": "trix"
}
```

## Empacotar como `.vsix`

```bash
cd editors/vscode
npx @vscode/vsce package
```

O arquivo `trix-lang-1.0.0.vsix` gerado pode ser instalado via `code --install-extension trix-lang-1.0.0.vsix`.
