---
name: trix-lang
description: Write, edit, debug, format, check, and build programs in the Trix programming language (.txr, v1.7.0). Use whenever the user works with .txr files, the trix / trix-lsp / trix-desktop CLI, Trix stdlib modules (console:, list:, map:, math:, text:, json:, convert:, file:, time:, http:, dom:), typed JS/npm extern interop, or Trix Source Maps v3.
---

# Trix (`v1.7.0`) — Agent Skill

Trix (`.txr`) is a statically typed language compiled by a zero-dependency Rust compiler to a single tree-shaken JavaScript ESModule (`.mjs`) with Source Maps v3. Blocks use `(...)`, **never `{}` or `;`**.

Full reference: `docs/REFERENCE.md` ([online](https://github.com/F4R0F4/Trix/blob/main/docs/REFERENCE.md)).

## Mandatory Verification Loop

Whenever you create or edit `.txr` code, run this loop until clean:

1. **Type-check & diagnose (structured JSON):**
   ```bash
   trix check --json [--target=web] <file.txr>
   ```
   Fix every diagnostic (`E0xx`) using its `hint` field. Use `--target=web` when the program uses `dom:`.
2. **Format deterministically:**
   ```bash
   trix fmt <file.txr>
   ```
3. **Run / build:**
   - CLI / Node.js (runs `node --enable-source-maps`): `trix run <file.txr>`
   - Bundle only (emits `.mjs` + `.mjs.map`): `trix build <file.txr> [out.mjs] [--target=node|--target=web] [--no-sourcemap]`
   - Web live reload: `trix dev <file.txr> [--port 3000] [--no-sourcemap]`
   - Native WebView desktop app: `trix desktop <file.txr> [--title "..."] [--width 1024] [--height 720]`

## Anti-Hallucination Rules (Strict)

- **No `{}` / `;` / `//` / `/* */` / `"..."`.** Use `(...)`, line comments `<>`, and single-quoted strings `'...'` (escapes: `\n`, `\t`, `\'`, `\\`).
- **No `+` on `text` and no implicit coercion.** Interpolate adjacent space-separated parts in `console:print`/`printLine` and content/CSS args of `dom:` (`'Total: ' (v * 2)` — wrap expressions/calls in `(...)`), use `text:join(parts, sep)`, or convert explicitly with `convert:toText` / `convert:toNum` / `convert:toBool`.
- **Mandatory `attribute:` for all assignments:** `attribute:x = 5`, `attribute:u.age = 20`, `attribute:m[k] = v`. Bare `x = 5` is a parse error.
- **Use `=` (not `:`) in `struct` and `map(...)` literals:** `User(name = 'Ana', age = 25)`, `map('a' = 1, 'b' = 2)`. Empty `[]`, `map()`, and `json:parse(raw)` require a typed context (`E038`).
- **No `null`, `undefined`, `any`, tuples, `switch`, or `match`.** Missing map keys (`m[k]`) and out-of-bounds list indices (`xs[i]`) throw `RangeError`; use `map:getOr(m, k, fallback)` for safe reads.
- **No chained comparisons:** `a < b < c` is a parse error. `if` / `while` conditions are strictly `bool` (no truthiness).
- **Distributed comparison:** `if a or b == 0 then` means `(a == 0) || (b == 0)`.
- **`vars(...)` and `let` placement:**
  - `vars(...)` allowed only at top-level (globals `state.*`) or directly inside a block / `fn` body (locals `_local_*`, no hoisting). **Forbidden** inside `if`, `else`, `while`, `for`, `try`, `catch`.
  - `let (expr = target)` creates a lazy read-only getter at top-level or direct block body. **Forbidden** in `if`/`else`/`while`/`for`/`try`/`catch` and `fn`. Must be pure, sync, and reference globals only (no locals, no I/O, no `extern`, no `list:`/`map:` mutators).
- **Pure `fn`:** isolated scope (may shadow globals), **cannot** read/write globals, call `console:`/`file:`/`time:`/`http:`/`dom:`/`extern`, use `load:`/`kill:`, or declare `let`. May mutate only its own local `vars(...)`. Must `return <expr>` or `throw <text>` on every code path.
- **Immutable bindings:** `attribute:` is forbidden on `let` targets, block/`fn` params, `for` loop vars, and `catch (err)` vars (`err` is `text`).
- **Top-level only:** `import './mod.txr'` and `extern './mod.mjs' as alias (...)`. Imported `.txr` files cannot contain executable top-level statements (`load:main()`, `attribute:`, `console:*`).
- **Targets (`E039`):** `file:*` and `console:read*` require `--target=node`; `dom:*` requires `--target=web` (or `trix dev` / `trix desktop`).
- **`extern` (`E030` / `E034` / `E037` / `E031`):** always impure (forbidden in `fn` and `let`); alias cannot collide with stdlib or another `extern`; optional `-> T` defaults to `void` (statement-only); rejects interpolated args.

## Quick Cheat-Sheet (`v1.7.0`)

### 34 Reserved Keywords
`vars`, `struct`, `fn`, `return`, `import`, `extern`, `async`, `let`, `attribute`, `num`, `text`, `char`, `bool`, `list`, `map`, `if`, `then`, `else`, `end`, `while`, `for`, `in`, `break`, `continue`, `try`, `catch`, `throw`, `or`, `and`, `not`, `load`, `kill`, `true`, `false`. (`as` is contextual inside `extern`.)

### Types & Defaults
| Type | Default | Notes |
| --- | --- | --- |
| `num` | `0` | IEEE 754 `f64` (`/` and `%` keep JS behavior) |
| `text` | `""` | UTF-8 string |
| `char` | `""` | Single-char string (distinct type from `text`) |
| `bool` | `false` | `true` / `false` |
| `list<T>` | `[]` | Recursive (`list<list<T>>`, `list<map<K, V>>`) |
| `map<K, V>` | `new Map()` | `K` must be primitive (`num\|text\|char\|bool`); JSON requires `K = text` |
| `StructName` | `_default_Name()` | Reference semantics; no cyclic definitions |

### Operator Precedence (High → Low)
1. Literals, `(expr)`, `fn(...)`, `mod:action(...)`, `.field`, `[idx]`
2. Unary `-` (`num`)
3. `*`, `/`, `%` (`num`)
4. `+`, `-` (`num`)
5. `==`, `!=` (`T`), `<`, `<=`, `>`, `>=` (`num`) — non-chaining
6. Unary `not` (`bool`)
7. `and` (`bool`)
8. `or` (`bool`)

### 11 Stdlib Modules
| Module | Sync/Async | Pure (`fn` / `let`) | Target | Key Actions |
| --- | --- | --- | --- | --- |
| `list:` | Sync | `len`/`slice`/`concat` pure; mutators local-only in `fn` | Both | `len`, `slice`, `concat`, `push`, `pop`, `removeAt`, `clear` |
| `map:` | Sync | `len`/`has`/`getOr`/`keys`/`values` pure; mutators local-only in `fn` | Both | `len`, `has`, `getOr`, `keys`, `values`, `set`, `remove`, `clear` |
| `math:` | Sync | Yes / Yes | Both | `abs`, `floor`, `ceil`, `round`, `sqrt`, `min`, `max`, `pow` |
| `text:` | Sync | Yes / Yes | Both | `len`, `upper`, `lower`, `trim`, `contains`, `replace`, `split`, `join` |
| `json:` | Sync | Yes / Yes | Both | `stringify(v)`, `parse(raw)` (context-typed; `map<text, V>`) |
| `convert:` | Sync | Yes / Yes | Both | `toText(v)`, `toNum(v)` (`.`/`,`), `toBool(v)` |
| `console:` | Async | No / No | `print*` both; `read*` **node** | `print`, `printLine`, `read`, `readNum`, `readChar`, `readBool`, `readKey` |
| `file:` | Async | No / No | **node** | `read`, `write`, `append`, `exists` |
| `time:` | `now` Sync; `sleep` Async | No / No | Both | `now()`, `sleep(ms)` |
| `http:` | Async | No / No | Both | `get(url)`, `post(url, body)`, `postJson(url, body)` |
| `dom:` | Sync (`wait*` Async) | No / No | **web** | `setHtml`, `setText`, `appendHtml`, `appendCss`, `setCss`, `remove`, `value`, `setValue`, `addClass`, `removeClass`, `waitEvent`, `waitClick` |

## Idiomatic Example

```trix
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
)

struct Item(
  text: name
  num: price
)

fn sumPrices(list<Item>: xs) -> num (
  vars(num: total)
  for (it in xs) (
    if it.price < 0 then throw 'negative price'
    attribute:total = total + it.price
  )
  return total
)

vars(
  list<Item>: cart
  num: total
)

main(
  let (sumPrices(cart) = total)
  attribute:cart = [Item(name = 'Book', price = helper:clamp(40, 0, 100))]
  try (
    if total > 30 then
      console:printLine('high=' total)
    else if total > 0 then
      console:printLine('low=' total)
    else
      console:printLine('empty')
    end
  ) catch (err) (
    console:printLine('err=' err)
  )
)

load:main()
```

Note: Inline `if cond then stmt` takes no `end`; multiline `if ... then ... else if ... then ... else ... end` uses a single `end`. `for (i in 0..10)` is half-open `[0, 10)`. `kill:blockName()` cooperatively aborts async calls via `AbortController`.
