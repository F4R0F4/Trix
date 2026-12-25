# Trix (`.txr`)

**Trix** é uma linguagem de programação tipada estaticamente, de sintaxe legível e próxima da fala humana, que transpila para **JavaScript ESModules (`.mjs`)** (Node.js / Bun / navegador) por meio de um compilador escrito em **Rust** com **zero dependências externas**.

## Destaques da v0.6.0

- **Biblioteca Padrão (Stdlib) síncrona e pura (`math:`, `text:`, `json:`):**
  - `math:`: `abs`, `floor`, `ceil`, `round`, `sqrt`, `min`, `max`, `pow` (permitido em blocos, `fn` e `let`).
  - `text:`: `len`, `upper`, `lower`, `trim`, `contains`, `replace`, `split`, `join` (permitido em blocos, `fn`, `let` e interpolação).
  - `json:`: `json:stringify(val)` e `json:parse(raw)` 100% tipados (sem `any`), com inferência do tipo esperado `T` no contexto e validação recursiva de schema em runtime (`TypeError` se divergir de `T`).
- **Módulo de arquivos assíncrono (`file:`):** `file:read`, `file:write`, `file:append` e `file:exists` sobre `node:fs/promises`, com `await` + `AbortController` em blocos e proibição estática dentro de `fn` e `let`.
- **Polish de `list:` em caminhos mutáveis:** `list:push`, `list:pop` e `list:clear` agora aceitam caminhos encadeados de `struct`/lista (ex.: `list:push(user.profile.tags, 'x')`), mantendo o bloqueio em parâmetros, variáveis de `for`, alvos de `let` e globais em `fn`.
- **Registros tipados (`struct`):** declaração no nível superior com campos escalares, `list<T>` ou outras `struct` (com detecção estática de ciclos), construtor nomeado `User(name = 'Ana', age = 25, active = true)` (ordem livre) e construtor padrão `User()` via fábrica `_default_User()`.
- **Listas tipadas 1D (`list<T>`):** suporte a tipos escalares e `struct`, literais homogêneos `[10, 20, 30]`, inferência de `[]` por contexto, indexação segura com `RangeError` explícito e iteração `for (item in lista)`.
- **Reatividade nativa:** `attribute:` para atribuição imediata e `let (expressao = destino)` para fórmulas lazy/reativas com detecção estática de ciclos.
- **Ciclo de vida explícito de blocos e funções puras (`fn`):** blocos nomeados `nome( ... )` sem `{}` nem `;`, `load:` idempotente com parâmetros/escopo local, `kill:` com `AbortController`, e funções puras `fn`/`return` com recursão e retorno garantido.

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

Você pode compilar um arquivo `.txr` para `.mjs` ou compilar e executar diretamente com `trix run`:

```bash
# Apenas compilar (gera dist/<nome>.mjs por padrão)
cargo run -- examples/calc.txr
cargo run -- examples/calc.txr dist/meu_calc.mjs

# Compilar e executar imediatamente (usa node, com fallback para bun)
cargo run -- run examples/v06_demo.txr
cargo run -- run examples/v05_demo.txr
cargo run -- run examples/v04_demo.txr
cargo run -- run examples/v03_demo.txr
```

## Exemplo Rápido

```trix
fn sumList(list<num>: xs) -> num (
  vars(
    num: acc
  )
  for (x in xs) (
    attribute:acc = acc + x
  )
  return acc
)

vars(
  list<num>: scores
  num: total
)

main(
  let (sumList(scores) = total)
  attribute:scores = [10, 20, 30]
  list:push(scores, 40)
  attribute:scores[0] = 15

  console:printLine('len=' (list:len(scores)) ', total=' total)

  for (s in scores) (
    console:printLine('score: ' s)
  )
)

load:main()
```

## Documentação e Exemplos

- **Especificação oficial da linguagem:** [SPEC.md](./SPEC.md)
- **Exemplos prontos:** [examples/](./examples/)
  - [examples/calc.txr](./examples/calc.txr) — entrada interativa, condição distribuída, fórmula `let`, `kill:main()` e `console:readKey()`
  - [examples/v02_demo.txr](./examples/v02_demo.txr) — `not`, `%`, `while`, `for`, `break`/`continue`, parâmetros e `vars` local
  - [examples/v03_demo.txr](./examples/v03_demo.txr) — funções puras/recursivas (`fn`), `fn` em `let` e cancelamento com `AbortController`
  - [examples/v04_demo.txr](./examples/v04_demo.txr) — listas tipadas 1D (`list<T>`), módulo `list:`, `for-in` e `fn` com listas
  - [examples/v05_demo.txr](./examples/v05_demo.txr) — registros tipados (`struct`), acesso/mutação de campos, `list<Struct>`, `fn` pura e `let` reativo
  - [examples/v06_demo.txr](./examples/v06_demo.txr) — Stdlib (`math:`, `text:`, `json:`, `file:`) e mutação de `list:` em caminhos de `struct`
