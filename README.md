# Trix (`.txr`)

**Trix** é uma linguagem de programação tipada estaticamente, de sintaxe legível e próxima da fala humana, que transpila para **JavaScript ESModules (`.mjs`)** (Node.js / Bun / navegador) por meio de um compilador escrito em **Rust** com **zero dependências externas**.

## Destaques da v0.5.0

- **Registros tipados (`struct`):** declaração no nível superior com campos escalares, `list<T>` ou outras `struct` (com detecção estática de ciclos), construtor nomeado `User(name = 'Ana', age = 25, active = true)` (ordem livre) e construtor padrão `User()` via fábrica `_default_User()`.
- **Acesso e mutação de campos + `list<Struct>`:** leitura encadeável (`user.name`, `users[0].name`), escrita tipada (`attribute:user.age = 18`, `attribute:users[0].age = 18`), listas de structs (`list<User>`) com `for (u in users)`, funções puras `fn` recebendo/retornando `struct` e fórmulas `let` reativas rastreando campos.
- **Listas tipadas 1D (`list<T>`):** suporte a tipos escalares e `struct`, literais homogêneos `[10, 20, 30]`, inferência de `[]` por contexto e indexação segura (`scores[i]` e `attribute:scores[i] = valor`) com `RangeError` explícito em runtime.
- **Módulo nativo síncrono `list:`:** `list:len`, `list:push`, `list:pop`, `list:clear`, `list:slice` e `list:concat` (sem `await`), com checagem estática de mutabilidade.
- **Iteração `for-in` sobre listas:** `for (item in lista) ( ... )` com inferência de tipo, escopo local somente-leitura e sem shadowing, convivendo com `for (i in 0..10)`.
- **Reatividade nativa:** `attribute:` para atribuição imediata e `let (expressao = destino)` para fórmulas lazy/reativas com detecção estática de ciclos.
- **Ciclo de vida explícito de blocos:** blocos nomeados `nome( ... )` sem `{}` nem `;`, `load:` idempotente com parâmetros e escopo local, e `kill:` com cancelamento real via `AbortController`.
- **Funções puras tipadas (`fn` / `return`):** funções síncronas com recursão direta/indireta, pureza estrita e checagem de retorno garantido.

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
