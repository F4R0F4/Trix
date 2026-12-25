# Trix (`.txr`)

**Trix** é uma linguagem de programação tipada estaticamente, de sintaxe legível e próxima da fala humana, que transpila para **JavaScript ESModules (`.mjs`)** (Node.js / Bun / navegador) por meio de um compilador escrito em **Rust** com **zero dependências externas**.

## Destaques da v0.8.0

- **Tratamento de erros (`try` / `catch` / `throw`):**
  - Captura segura e tipada de erros customizados (`throw 'mensagem'`) e exceções de runtime (`RangeError` de `list:`, `TypeError`/`SyntaxError` de `json:parse` e falhas de `file:` em blocos).
  - Variável `err` do `catch (err)` com tipo `text`, escopo local, somente-leitura e sem shadowing.
  - Suporte completo em blocos e funções puras `fn` (incluindo análise de retorno garantido) e proteção cooperativa com `AbortController` em blocos (`if (_ctrl.signal.aborted) return;` no `catch` e após `while` com condição assíncrona).
- **Módulos e múltiplos arquivos (`import`) com bundle único `.mjs`:**
  - Sintaxe de topo `import './math_utils.txr'` / `import './models/user.txr'` com resolução relativa ao arquivo atual.
  - Suporte a imports transitivos e grafos em diamante deduplicados por caminho canônico (cada arquivo entra uma única vez no bundle final `dist/<nome>.mjs`).
  - Detecção estática de ciclos entre arquivos (`a.txr -> b.txr -> a.txr`) e proibição de instruções executáveis de topo em arquivos importados.
  - Compartilhamento de `struct`, `fn`, blocos nomeados e `vars(...)` globais entre arquivos.
- **Diagnósticos multi-arquivo (`SourceMap`):**
  - Erros léxicos, sintáticos e semânticos apontam o arquivo `.txr` exato com `{arquivo}:{linha}:{coluna}` e trecho destacado com `^~~~`.
- **Biblioteca Padrão (Stdlib) tipada (`math:`, `text:`, `json:`, `file:`):**
  - `math:`, `text:` e `json:` (síncronos e puros, sem `any`, com validação recursiva de schema em `json:parse`).
  - `file:` assíncrono sobre `node:fs/promises` com `await` + `AbortController` em blocos.
- **Registros tipados (`struct`) e listas tipadas 1D (`list<T>`):**
  - Construtores nomeados `User(name = 'Ana', age = 25)` e padrão `User()`, acesso/mutação encadeada de campos (`.`), `list<Struct>`, indexação segura (`RangeError`) e `for (item in lista)`.
- **Reatividade nativa, blocos e funções puras (`fn`):**
  - `attribute:` imediato, `let (expressao = destino)` lazy/reativo com detecção de ciclos, blocos `nome( ... )` com `load:`/`kill:` (`AbortController`) e funções puras `fn`/`return` com recursão e retorno garantido.

## Requisitos e Build

- [Rust](https://www.rust-lang.org/) (Edition 2021)
- [Node.js](https://nodejs.org/) (ou [Bun](https://bun.sh/)) para executar os arquivos `.mjs` gerados

```bash
# Compilar o compilador em modo release
cargo build --release

# Executar toda a suíte de testes
cargo test
```

## Uso da CLI

Você pode compilar um arquivo `.txr` (ou um projeto multi-arquivo com `import`) para um único `.mjs` ou compilar e executar diretamente com `trix run`:

```bash
# Apenas compilar (gera dist/<nome>.mjs por padrão)
cargo run -- examples/v07_multi/main.txr
cargo run -- examples/calc.txr dist/meu_calc.mjs

# Compilar e executar imediatamente (usa node, com fallback para bun)
cargo run -- run examples/v08_demo.txr
cargo run -- run examples/v07_multi/main.txr
cargo run -- run examples/v06_demo.txr
cargo run -- run examples/v05_demo.txr
cargo run -- run examples/v04_demo.txr
cargo run -- run examples/v03_demo.txr
```

## Exemplo Rápido (`try` / `catch` / `throw` — `v0.8.0`)

```trix
fn requirePositive(num: x) -> num (
  if x <= 0 then throw 'valor deve ser positivo'
  return x
)

main(
  try (
    console:printLine('ok=' (requirePositive(-1)))
  ) catch (err) (
    console:printLine('erro capturado: ' err)
  )
)

load:main()
```

## Documentação e Exemplos

- **Especificação oficial da linguagem:** [SPEC.md](./SPEC.md)
- **Exemplos prontos:** [examples/](./examples/)
  - [examples/v08_demo.txr](./examples/v08_demo.txr) — tratamento de erros (`try`/`catch`/`throw`) capturando erro customizado em `fn`, `RangeError` de `list:`, `TypeError` de `json:parse` e falha de `file:read`
  - [examples/v07_multi/main.txr](./examples/v07_multi/main.txr) — projeto multi-arquivo (`import` transitivo, diamante deduplicado, `struct`, `fn`, bloco nomeado e `vars` compartilhados em bundle único `.mjs`)
  - [examples/v06_demo.txr](./examples/v06_demo.txr) — Stdlib (`math:`, `text:`, `json:`, `file:`) e mutação de `list:` em caminhos de `struct`
  - [examples/v05_demo.txr](./examples/v05_demo.txr) — registros tipados (`struct`), acesso/mutação de campos, `list<Struct>`, `fn` pura e `let` reativo
  - [examples/v04_demo.txr](./examples/v04_demo.txr) — listas tipadas 1D (`list<T>`), módulo `list:`, `for-in` e `fn` com listas
  - [examples/v03_demo.txr](./examples/v03_demo.txr) — funções puras/recursivas (`fn`), `fn` em `let` e cancelamento com `AbortController`
  - [examples/v02_demo.txr](./examples/v02_demo.txr) — `not`, `%`, `while`, `for`, `break`/`continue`, parâmetros e `vars` local
  - [examples/calc.txr](./examples/calc.txr) — entrada interativa, condição distribuída, fórmula `let`, `kill:main()` e `console:readKey()`
