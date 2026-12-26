---
name: trix-lang
description: Write, edit, debug, format, check, build, package, and accelerate programs in the Trix programming language (.txr, v1.9.0). Use whenever the user works with .txr files, the trix / trix-lsp / trix-desktop / trix-wasm CLI, Trix stdlib modules (console:, list:, map:, math:, text:, json:, convert:, file:, time:, http:, dom:), typed JS/npm extern interop, Source Maps v3, trix package, or WebAssembly acceleration (--wasm with linear memory for list<num> and scalar structs).
---

# Trix (`v1.9.0`) — Agent Skill

Trix (`.txr`) is a statically typed language compiled by a zero-dependency Rust compiler to a single tree-shaken JavaScript ESModule (`.mjs`) with Source Maps v3 and an optional zero-dependency WebAssembly v1 accelerator (`--wasm` / `trix-wasm`). Blocks use `(...)`, **never `{}` or `;`**.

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
3. **Run / build / package:**
   - CLI / Node.js (runs `node --enable-source-maps`, fallback Bun): `trix run <file.txr> [out.mjs] [--no-sourcemap] [--wasm]`
   - Bundle only (emits `.mjs` + `.mjs.map` + optional `.wasm`): `trix build <file.txr> [out.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]`
   - Web live reload (serves `.mjs.map` and `.wasm` with `application/wasm`): `trix dev <file.txr> [--port 3000] [--no-sourcemap] [--wasm]`
   - Standalone Wasm CLI: `trix-wasm build|run <file.txr> [out.mjs] [--target=node|--target=web] [--no-sourcemap]`
   - Native WebView desktop app: `trix desktop <file.txr> [--title "..."] [--width 1024] [--height 720]`
   - Distributable desktop bundle (`.AppDir`/`.AppImage` on Linux or portable dir): `trix package <file.txr> [--name "..."] [--title "..."] [--width 1024] [--height 720] [--out <dir>] [--target appimage|dir]`
   - Source Maps v3 (`.mjs.map` + `//# sourceMappingURL=...`) are emitted automatically by `build`/`run`/`dev`; pass `--no-sourcemap` to disable.

## Anti-Hallucination Rules (Strict)

- **No `{}` / `;` / `//` / `/* */` / `"..."`.** Use `(...)`, line comments `<>`, and single-quoted strings `'...'` (escapes: `\n`, `\t`, `\'`, `\\`).
- **No `+` on `text` and no implicit coercion.** Interpolate adjacent space-separated parts in `console:print`/`printLine` and content/CSS args of `dom:` (`'Total: ' (v * 2)` — wrap expressions/calls in `(...)`), use `text:join(parts, sep)`, or convert explicitly with `convert:toText` / `convert:toNum` / `convert:toBool`.
- **Mandatory `attribute:` for all assignments:** `attribute:x = 5`, `attribute:u.age = 20`, `attribute:xs[i] = val`, `attribute:m[k] = v`. Bare `x = 5` is a parse error.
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
- **Targets (`E039`):** `file:*` and `console:read*` require `--target=node`; `dom:*` requires `--target=web` (or `trix dev` / `trix desktop` / `trix package`).
- **`extern` (`E030` / `E034` / `E037` / `E031`):** always impure (forbidden in `fn` and `let`); alias cannot collide with stdlib or another `extern`; optional `-> T` defaults to `void` (statement-only); rejects interpolated args.

## WebAssembly Accelerator & Linear Memory (`--wasm`, `v1.9.0`)

- **Scalar `fn`:** compiles pure `fn` using `num` (`f64`), `bool` (`i32`), arithmetic (exact JS `%` with `i32.rem_u` fast-paths for proven integer `for` ranges), comparisons, short-circuit logic, loops, recursion, and `math:` (`sqrt`, `abs`, `floor`, `ceil`, `min`, `max`) to `<out>.wasm` embedded as Base64.
- **Linear memory (`memory`) — emitted only when needed:** scalar-only modules emit **no** `Import`/`Memory`/`Global`. When an eligible `fn` uses `list<num>` or scalar `struct` (fields only `num`/`bool`), `trix-wasm` emits:
  - `Import` `env.oob () -> ()` throwing strict `RangeError` (`"List index out of bounds"`),
  - `Memory` exported as `"memory"` (1 initial 64 KiB page, auto-grows via `memory.grow`),
  - `Global` `__heap_ptr` (8-byte aligned bump allocator; `__trix_reset_heap()` runs in `finally` when `_wasmDepth === 0`).
- **Supported linear-memory ops:**
  - `list<num>`: `[]`, `[...]`, `xs[i]`, `attribute:xs[i] = val` (strict `RangeError` if `idx < 0 || idx >= len || idx != trunc(idx)`), `list:len(xs)`, `list:push(xs, val)` (`cap * 2`, min 4), `for (x in xs)` (re-reads `len`/`data_ptr` safely across realloc).
  - Scalar `struct` (`num`/`bool`, 8-byte aligned): `Struct(k = v)`, `Struct()` (zero-initializes omitted fields), `s.field`, `attribute:s.field = val`, passing/returning between Wasm `fn`s.
- **JS ↔ Wasm bridge:** uses fresh `DataView` over `_wasmExports.memory.buffer`, syncs mutable params back to JS, preserves return identity, guards recursion with `_wasmDepth`, uses zero `Buffer.from`/`node:*` (works in Node.js, Bun, and `--target=web` standalone with exact Source Maps v3).
- **Automatic fallback:** `fn` touching `text`, `char`, `map`, non-`num` `list<T>`, non-scalar `struct`, `try`/`catch`/`throw`, `json:`, `convert:` (or calling them transitively) stays in JS automatically.

## Quick Cheat-Sheet (`v1.9.0`)

### 34 Reserved Keywords
`vars`, `struct`, `fn`, `return`, `import`, `extern`, `async`, `let`, `attribute`, `num`, `text`, `char`, `bool`, `list`, `map`, `if`, `then`, `else`, `end`, `while`, `for`, `in`, `break`, `continue`, `try`, `catch`, `throw`, `or`, `and`, `not`, `load`, `kill`, `true`, `false`. (`as` is contextual inside `extern`.)

### Types & Defaults
| Type | Default | Notes |
| --- | --- | --- |
| `num` | `0` | IEEE 754 `f64` (`/` and `%` keep JS behavior) |
| `text` | `""` | UTF-8 string |
| `char` | `""` | Single-char string (distinct type from `text`) |
| `bool` | `false` | `true` / `false` |
| `list<T>` | `[]` | Recursive (`list<list<T>>`, `list<map<K, V>>`); `list<num>` eligible for `--wasm` linear memory |
| `map<K, V>` | `new Map()` | `K` must be primitive (`num\|text\|char\|bool`); JSON requires `K = text` |
| `StructName` | `_default_Name()` | Reference semantics; no cyclic definitions; scalar (`num`/`bool`) eligible for `--wasm` |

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

struct Vec3(
  num: x
  num: y
  num: z
  bool: active
)

<> Pure fn with list<num> + scalar struct (eligible for --wasm linear memory)
fn sumScaled(num: n, num: factor) -> num (
  vars(
    list<num>: xs
    Vec3: v
    num: total
  )
  attribute:v = Vec3(x = factor, y = 2, z = 3, active = true)
  for (i in 0..n) (
    list:push(xs, i * v.x)
  )
  attribute:xs[0] = v.y
  for (val in xs) (
    attribute:total = total + val
  )
  return total
)

vars(
  num: limit, score
)

main(
  let (sumScaled(limit, 10) = score)
  attribute:limit = helper:clamp(5, 0, 100)
  try (
    if score > 50 then
      console:printLine('high=' score)
    else if score > 0 then
      console:printLine('low=' score)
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
