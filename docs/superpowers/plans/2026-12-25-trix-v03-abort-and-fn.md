# Trix v0.3 Implementation Plan (`AbortController` + pure `fn`/`return`)

> **For agentic workers:** REQUIRED SUB-SKILL: Execute via `/swarm` using 3 workers with strict non-overlapping file ownership (`lexer-parser`, `semantic-codegen`, `verifier`). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement real cross-block `kill:` cancellation via `AbortController` and strictly pure typed functions (`fn`/`return`, Option A) for Trix `v0.3`.

**Architecture:** Extend lexer/AST/parser with `fn`, `return`, `->`, `FnDef`, `Stmt::Return`, and `ExprKind::FnCall`. Extend semantic analysis with `FnSig` in `SymbolTable`, `FnCall` argument tracking in `dependency.rs`, strict purity + definite-return checking in `type_checker.rs`, and update `codegen/javascript.rs` to emit synchronous `_fn_*` functions and replace `_active = new Set()` with `_active = new Map()` holding `AbortController` instances with cooperative `{ signal }` propagation.

**Tech Stack:** Rust (`edition = "2021"`, zero external dependencies), JavaScript ESModules runtime (Node.js / Bun).

**Spec:** [SPEC.md](../../../SPEC.md) (`§1` and `§1.2`, `§8`).

## Global Constraints

- Zero external dependencies in `Cargo.toml` (only Rust `std`).
- Compile and pass `cargo test` with **0 errors and 0 warnings**.
- All 55 existing tests from `v0.2.0` must continue passing without regression.
- Strict static typing with no implicit conversions.
- No hoisting for local `vars(...)`; no shadowing across params, local `vars(...)`, `for` vars, and globals; no name collisions among `fn`, blocks, and global `vars`.
- `fn` is strictly pure (Option A): only params, local `vars(...)`, local `for` vars, and calls to other `fn`. No global reads/writes, no `console:*`, no `load:`/`kill:`, no `let`.

## Review Focus

1. `let` formula calling a pure `fn` with global arguments (`let (add(v1, v2) = sum)`) must track `v1` and `v2` in `dependency.rs` so indirect cycles like `let (add(sum, 1) = sum)` are detected. (Pinned in Task 3: `detects_let_cycle_through_fn_call`.)
2. `fn` with an `if` missing an `else` (only returning in `then`) must fail definite-return checking even when a loop follows or nothing follows. (Pinned in Task 3: `rejects_fn_missing_definite_return`.)
3. `fn` attempting to **read** a global variable from `vars(...)` must fail purity checking even though the variable exists in `symbols.vars`. (Pinned in Task 3: `rejects_impure_fn_operations`.)
4. `kill:worker()` invoked while `worker` is awaiting or looping must abort `_ctrl.signal`, stop `worker` cooperatively without hanging, and leave `_active` without stale entries. (Pinned in Task 3: `generates_abort_controller_for_kill` + Node.js runtime test in `trix run`.)
5. `fn` with 0 parameters (`fn answer() -> num ( return 42 )`) and direct/indirect recursion (`factorial(5) == 120`, `isEven`/`isOdd`) must parse, type-check, and run cleanly. (Pinned in Task 3: `parses_fn_zero_params_and_recursion`, `accepts_valid_pure_and_recursive_fns`, `examples/v03_demo.txr`.)

---

### Task 1: Lexer, AST & Parser (`lexer-parser`)

**Files:**
- Modify: `src/lexer.rs`
- Modify: `src/parser/ast.rs`
- Modify: `src/parser/parser.rs`

**Interfaces:**
- Consumes: existing `TokenKind`, `Span`, `VarType`, `VarDecl`, `Param`, `Expr`, `Stmt`, `TopLevelItem`.
- Produces (fixed contract for Task 2):
  - `TokenKind::{Fn, Return, Arrow}` (`"fn"`, `"return"`, `"->"`).
  - `pub struct FnDef { pub name: String, pub params: Vec<Param>, pub return_type: VarType, pub body: Vec<Stmt>, pub span: Span }`.
  - `TopLevelItem::FnDef(FnDef)`.
  - `Stmt::Return { value: Expr, span: Span }`.
  - `ExprKind::FnCall { name: String, args: Vec<Expr> }`.

- [ ] **Step 1: Extend `src/lexer.rs`**
  - Add `TokenKind::Fn`, `TokenKind::Return`, and `TokenKind::Arrow`.
  - In `tokenize()`, match `"fn" => TokenKind::Fn`, `"return" => TokenKind::Return`, and in `'-'`, check `if self.peek() == Some('>')` after advancing `'-'` to emit `TokenKind::Arrow` (keeping `TokenKind::Minus` otherwise).
  - Add unit test `fn_return_and_arrow_tokens` in `lexer::tests`.
- [ ] **Step 2: Extend `src/parser/ast.rs`**
  - Add `FnDef`, `TopLevelItem::FnDef(FnDef)`, `Stmt::Return { value: Expr, span: Span }`, and `ExprKind::FnCall { name: String, args: Vec<Expr> }`.
- [ ] **Step 3: Extend `src/parser/parser.rs`**
  - In `parse_program()`: match `TokenKind::Fn => items.push(TopLevelItem::FnDef(self.parse_fn_def()?))`.
  - Implement `parse_fn_def(&mut self) -> Result<FnDef, ParseError>`:
    - `fn <ident> ( <optional typed param list> ) -> <VarType> ( <stmt>* )`.
    - Reuse the existing typed parameter parsing logic and `parse_paren_body("fn")`.
  - In `parse_single_stmt()`: handle `TokenKind::Return` -> parse `value = self.parse_expr()?` and return `Stmt::Return { value, span }`.
  - Update `stmt_span()` for `Stmt::Return { span, .. }`.
  - In `parse_primary()`: when `TokenKind::Ident(name)` is followed by `TokenKind::LParen` (not `:`), parse comma-separated `Expr` arguments (allowing newlines) and return `ExprKind::FnCall { name, args }`.
    - **Note:** in `parse_call_args()`, check carefully so `console:printLine(factorial(5))` parses `factorial(5)` as a single `CallArg::Expr(FnCall)` and `console:printLine('5! = ' factorial(5))` works cleanly (`is_interp_part` already accepts `Ident`).
- [ ] **Step 4: Handoff**
  - Post `@semantic-codegen [done] lexer, ast e parser v0.3 prontos` with a brief summary (do not wait for `cargo test` until Task 2 finishes).

---

### Task 2: Semantics & Codegen (`semantic-codegen`)

**Files:**
- Modify: `src/semantic/symbols.rs`
- Modify: `src/semantic/dependency.rs`
- Modify: `src/semantic/type_checker.rs`
- Modify: `src/codegen/javascript.rs`

**Interfaces:**
- Consumes: Task 1's `FnDef`, `TopLevelItem::FnDef`, `Stmt::Return`, `ExprKind::FnCall`.
- Produces:
  - `pub struct FnSig { pub params: Vec<VarType>, pub return_type: VarType }` in `src/semantic/symbols.rs`.
  - `SymbolTable.functions: HashMap<String, FnSig>` (rejecting duplicates and name collisions with `vars` or `blocks`).
  - Complete purity, definite-return, and `FnCall` arg dependency checking.
  - Synchronous `_fn_<name>(...)` emission and `_active = new Map()` + `AbortController` cooperative cancellation in `src/codegen/javascript.rs`.

- [ ] **Step 1: Update `src/semantic/symbols.rs`**
  - Add `FnSig { pub params: Vec<VarType>, pub return_type: VarType }` and `pub functions: HashMap<String, FnSig>`.
  - Collect `TopLevelItem::FnDef(f)` in `SymbolTable::build`, rejecting duplicate function names and collisions with existing `vars` or `blocks` (and vice-versa if a var/block shares a name with a previously collected `fn`).
- [ ] **Step 2: Update `src/semantic/dependency.rs`**
  - Ignore `TopLevelItem::FnDef(_)` (cannot contain `let`).
  - In `collect_expr_idents()`, add `ExprKind::FnCall { args, .. }` and recurse on every arg expression so `let (add(v1, v2) = sum)` tracks `v1` and `v2`.
- [ ] **Step 3: Update `src/semantic/type_checker.rs`**
  - Thread `fn_ctx: Option<&VarType>` (the enclosing `fn`'s return type, `None` inside blocks/top-level) through `check_stmt`, `check_condition`, `infer_expr`, and `check_call`.
  - For `TopLevelItem::FnDef(f)`:
    - Register `f.params` in a fresh `locals` map (rejecting collisions with `symbols.vars` or duplicate params; `mutable: false, kind: "parâmetro"`).
    - Check `f.body` with `fn_ctx: Some(&f.return_type)`, `in_block: true`, `in_nested_scope: false`, `loop_depth: 0`.
    - Run `stmts_always_return(&f.body) -> bool`:
      - Returns `true` if a statement is `Stmt::Return { .. }`, or `Stmt::If { then_body, else_body: Some(e), .. }` where both branches return, or `Stmt::Pipe { steps, .. }` where any step returns. (Conservative: `while`/`for` return `false`.)
      - If `false`, push `SemanticError` requiring a guaranteed return of `f.return_type`.
  - Enforce strict purity when `fn_ctx.is_some()`:
    - `Stmt::LetFormula`, `Stmt::Load`, `Stmt::Kill`, `Stmt::Call` / `ExprKind::Call` (`console:*`): emit purity `SemanticError`.
    - `Stmt::Attribute`: target must exist in `locals` (global write rejected with purity error; immutable local rejected as before).
    - `resolve_var_type(name, symbols, locals, pure_fn)`: when `pure_fn` is true, look up ONLY in `locals` — if not in `locals`, emit purity error if `symbols.vars.contains_key(name)` else undeclared variable error.
  - `Stmt::Return { value, span }`:
    - If `fn_ctx` is `None`, emit `SemanticError` (`"'return' só pode ser usado dentro de 'fn'"`).
    - Otherwise infer `value` type and require exact match with `expected`.
  - `ExprKind::FnCall { name, args }`:
    - Look up `sig` in `symbols.functions` (error if unknown).
    - Validate `args.len() == sig.params.len()` and strict type match per argument.
    - Return `Some(sig.return_type.clone())`.
  - Also reject `Stmt::Attribute` on `let` targets, duplicate `vars`, etc. (preserving all v0.2 behavior).
- [ ] **Step 4: Update `src/codegen/javascript.rs`**
  - Emit pure functions before blocks as synchronous JS functions:
    `function _fn_{name}(_local_p1, ...) { ... }` (no `_active`, no `_ctrl`, no `async`).
  - Emit `ExprKind::FnCall { name, args }` as `_fn_{name}({emitted_args})` (no `await`).
  - Emit `Stmt::Return { value, .. }` as `{pad}return {};\n`.
  - Replace `const _active = new Set();` with `const _active = new Map();`:
    - In `_block_{name}(...)`:
      ```js
      if (_active.has("name")) return;
      const _ctrl = new AbortController();
      _active.set("name", _ctrl);
      try { ... } finally {
        if (_active.get("name") === _ctrl) _active.delete("name");
      }
      ```
    - Pass `in_block: bool` in `emit_stmt` (true inside `_block_*`, false inside `_fn_*` and `_entry()`):
      - `Stmt::Kill { target, .. }`: emit `_active.get("{target}")?.abort(); _active.delete("{target}");` (plus ` return;` if `target == current_block`).
      - After `await _block_{target}(...);` and after `await _{module}.{action}(...);` when `in_block`, emit `if (_ctrl.signal.aborted) return;`.
      - Inside `Stmt::Call` / `ExprKind::Call` for `_console` reads (`read`, `readNum`, `readChar`, `readBool`, `readKey`) when `in_block`: pass `_ctrl.signal` as the second argument (or `"", _ctrl.signal` when 0 args).
      - At the top of `Stmt::While` and `Stmt::For` loop bodies when `in_block`: emit `if (_ctrl.signal.aborted) return;`.
  - Update `RUNTIME_JS`:
    - `_question(prompt = "", signal)`: if `signal?.aborted`, return `Promise.resolve("")`; otherwise attach an `abort` listener on `signal` that removes the waiter from `_lineWaiters` and resolves `""` (cleaning up the listener on normal line resolution).
    - `read*` / `readKey` accept optional `signal` and forward it to `_question` (and in TTY `readKey`, also abort on `signal`).
    - Return cleanly when aborted without looping infinitely in `readNum` / `readBool` (check `if (signal?.aborted) return 0;` / `return false;`).
- [ ] **Step 5: Verify lib build and handoff**
  - Run `cargo check --lib` (must pass with 0 errors and 0 warnings).
  - Post `@verifier [done] semântica e codegen v0.3 compilando sem warnings` with a concise summary.

---

### Task 3: Tests, Demo, Docs & Runtime Verification (`verifier`)

**Files:**
- Modify: `tests/parser_tests.rs`
- Modify: `tests/semantic_tests.rs`
- Modify: `tests/codegen_tests.rs`
- Create: `examples/v03_demo.txr`
- Modify: `Cargo.toml` (`version = "0.3.0"`)
- Modify: `AI_CONTEXT.md`

**Interfaces:**
- Consumes: Task 1 and Task 2 completed and `cargo check --lib` green.
- Produces: full test coverage, passing `cargo test`, verified `examples/v03_demo.txr` + cross-block `kill:` abort test in Node.js, updated `Cargo.toml` and `AI_CONTEXT.md`.

- [ ] **Step 1: Add parser tests (`tests/parser_tests.rs`)**
  - `parses_fn_zero_params_and_recursion` (`fn answer() -> num ( return 42 )`, `fn factorial(num: n) -> num ( ... )`, `FnCall` inside `attribute:` and `console:printLine`).
- [ ] **Step 2: Add semantic tests (`tests/semantic_tests.rs`)**
  - `accepts_valid_pure_and_recursive_fns` (0-param, multi-param, direct recursion `factorial`, indirect recursion `isEven`/`isOdd`, `fn` called inside `let`).
  - `detects_let_cycle_through_fn_call` (`let (add(sum, 1) = sum)` fails with cycle error).
  - `rejects_fn_missing_definite_return` (`if` without `else`, empty `fn`).
  - `rejects_impure_fn_operations` (reading global var, writing global var, calling `console:printLine`, `load:`, `kill:`, `let`).
  - `rejects_invalid_fn_calls_and_return_outside_fn` (wrong arity, wrong arg type, wrong return type, `return` inside block, name collision `fn` vs block/global var).
- [ ] **Step 3: Add codegen tests (`tests/codegen_tests.rs`)**
  - `generates_sync_pure_fn_and_let_call` (`function _fn_add(_local_a, _local_b)`, no `async` on `_fn_`, `get sum() { return _fn_add(state.v1, state.v2); }`).
  - `generates_abort_controller_for_kill` (`const _active = new Map();`, `new AbortController()`, `_active.get("worker")?.abort();`, `if (_ctrl.signal.aborted) return;`, `_ctrl.signal`).
- [ ] **Step 4: Create `examples/v03_demo.txr` and bump `Cargo.toml` to `0.3.0`**
  - Demonstrate pure `fn add`, recursive `fn factorial`, 0-param `fn answer`, `fn` inside `let`, and cross-block `kill:worker()` canceling an active `worker` loop/block.
- [ ] **Step 5: Run full verification**
  - Run `cargo test` (must pass all tests with 0 errors and 0 warnings; report any failure/warning to `@lexer-parser` or `@semantic-codegen` by name and re-verify).
  - Run `cargo run -- run examples/v03_demo.txr` and verify exact expected output and exit code 0.
  - Run `cargo run -- examples/calc.txr` and a quick piped test (`printf "10\n2\nk\n" | node dist/calc.mjs`) to confirm no regression in `readNum`/`readKey`.
  - Test cross-block `kill:` aborting a pending `console:read()` via a short `/tmp` script (cleaned up right after) or verify `worker` stops promptly when aborted.
- [ ] **Step 6: Update `AI_CONTEXT.md` and report**
  - Update version (`v0.3.0`), test count, 25 keywords, `->`, `fn`/`return`, `AbortController`, and `examples/v03_demo.txr` (remove `kill:` `AbortController` from pending debt).
  - Post `@coordinator [done]` with summary, `cargo test` results, and Node.js runtime output.
