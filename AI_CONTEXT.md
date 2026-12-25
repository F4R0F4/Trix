# Contexto do Projeto — Trix (`.txr`) v0.4

Este arquivo existe para dar contexto imediato a qualquer IA (ou pessoa) que continuar o desenvolvimento da linguagem **Trix** em outro PC.

> **Fonte da verdade da gramática e semântica:** leia sempre [SPEC.md](./SPEC.md) antes de alterar lexer, parser, semântica ou codegen.

---

## 1. Visão Geral

- **Linguagem:** Trix (extensão `.txr`), versão atual `v0.4.0`
- **Compilador:** Rust (`edition = "2021"`, **zero dependências externas** no `Cargo.toml`)
- **Alvo de transpilação:** JavaScript ESModules (`.mjs`) para Node.js / Bun / navegador
- **Objetivos de design:**
  - Sintaxe legível e próxima da fala humana (blocos `nome( ... )`, sem `{}` nem `;`).
  - Reatividade nativa (`attribute:` para atribuição imediata e `let (expr = destino)` para fórmulas lazy/reativas).
  - Ciclo de vida explícito de blocos (`load:` idempotente e `kill:` com cancelamento real via `AbortController`).
  - Funções puras tipadas (`fn`/`return`) síncronas com recursão direta/indireta e checagem de retorno garantido.
  - Listas tipadas 1D (`list<T>`), módulo nativo síncrono `list:` e iteração `for (item in lista)` com `RangeError` explícito em runtime.
  - Zero ambiguidade semântica para IAs e interoperabilidade direta com o ecossistema JS.

---

## 2. Estado Atual (Verificado em 25/12/2026)

- Pipeline completo implementado e funcionando ponta a ponta:
  `Lexer -> Parser (AST) -> Análise Semântica (símbolos, tipos, pureza, retorno garantido, regras e ciclos em let) -> Codegen JS ESModule`
- **`cargo test`:** **73/73 testes passando**, **0 erros**, **0 warnings**:
  - `src/diagnostics.rs` (`diagnostics::tests`): **3/3 ok**
  - `src/lexer.rs` (`lexer::tests`): **11/11 ok**
  - `tests/parser_tests.rs`: **17/17 ok**
  - `tests/semantic_tests.rs`: **32/32 ok**
  - `tests/codegen_tests.rs`: **10/10 ok**
- **Recursos `v0.4` implementados e validados no Node.js:**
  - **Listas tipadas 1D (`list<T>`):** `list<num>`, `list<text>`, `list<char>`, `list<bool>` (listas aninhadas `list<list<T>>` rejeitadas no parser); literais homogêneos `[a, b, c]` e inferência de `[]` por contexto (`attribute:`, `return`, argumentos de `fn`/`load:`, `list:concat`, etc.).
  - **Indexação segura:** leitura `xs[i]` (`_list.get`) e escrita `attribute:xs[i] = valor` (`_list.set`, exigindo alvo mutável e índice `num`) com `RangeError` explícito em runtime para índices fora dos limites ou não inteiros.
  - **Módulo nativo síncrono `list:`** (sem `await`, permitido em `fn` conforme mutabilidade): `list:len`, `list:push`, `list:pop` (`RangeError` em lista vazia), `list:clear`, `list:slice` e `list:concat`.
  - **Iteração `for-in` sobre listas:** `for (item in lista) ( ... )` convivendo com `for (i in 0..10)`, com `item: T` somente-leitura, escopo local e sem shadowing.
  - **Integração com `fn` e `let`:** `fn` pode receber/retornar `list<T>` e mutar apenas listas locais da própria `fn`; fórmulas `let` rastreiam dependências em listas, indexação e `list:*` para detecção de ciclos.
  - **Documentação:** `README.md` criado em português e `examples/v04_demo.txr` adicionado.
- **Recursos `v0.3` e `v0.2` preservados sem regressão:**
  - Funções puras (`fn` / `return` / `->`), cancelamento real de `kill:` (`AbortController`), operadores `not` e `%`, loops `while`/`for` com `break`/`continue`, travas `let` vs `attribute:`, diagnósticos com `linha:coluna` + trecho `^~~~`, CLI `trix run`, e blocos com parâmetros + escopo local.
- **Exemplos validados no Node.js:**
  - `examples/v04_demo.txr` via `cargo run -- run examples/v04_demo.txr` → `status = 0`, imprime `popped=40, len=3, total=65`, `combined len=5, sub len=3`, `sub: 20/30/50`, `name: Ana/Beto/Clara`.
  - `RangeError` em runtime validado para acesso fora dos limites (`List index out of bounds`) e `list:pop` em lista vazia (`Cannot pop from empty list`).
  - `examples/v03_demo.txr` via `cargo run -- run examples/v03_demo.txr` → `status = 0`, imprime `answer=42, sum=15, 5!=120`, `worker step 1`, `worker step 2`, `stopper: aborting worker`, `main done` (cancelando `worker` antes dos passos 3–5).
  - `examples/calc.txr` compilado para `dist/calc.mjs` e validado em regressão:
    - Entrada `10\n2\nk\n` → `status = 0`, imprime `Result of 10 / 2 = 5`, `Press any key to exit...` e `You pressed: k`.
    - Entrada `10\n0\n` → `status = 0`, imprime `Error: values cannot be 0.` e encerra imediatamente via `kill:main()` (sem imprimir `Press any key to exit...`).

---

## 3. Estrutura do Projeto e Responsabilidades

```text
trix/
├── Cargo.toml                 # Pacote `trix` v0.4.0, edition 2021, sem dependências externas
├── README.md                  # Apresentação, instalação, uso da CLI e exemplo rápido em português
├── SPEC.md                    # Especificação oficial da linguagem v0.4
├── AI_CONTEXT.md              # Este arquivo de handoff para próximas IAs
├── examples/
│   ├── calc.txr               # Exemplo completo (divisão, condição distribuída, kill, readKey)
│   ├── v02_demo.txr           # Demo v0.2 (not, %, while, for, break/continue, parâmetros e vars local)
│   ├── v03_demo.txr           # Demo v0.3 (fn pura/recursiva, fn em let, kill: com AbortController)
│   └── v04_demo.txr           # Demo v0.4 (list<T> 1D, módulo list:, indexação, for-in, fn com listas)
├── dist/
│   └── calc.mjs               # Saída JS ESModule gerada pelo compilador
├── src/
│   ├── lib.rs                 # Expõe `pub mod codegen, diagnostics, lexer, parser, semantic`
│   ├── main.rs                # CLI: `trix <arquivo.txr> [saida.mjs]` e `trix run <arquivo.txr> [saida.mjs]`
│   ├── diagnostics.rs         # Conversão `Span` -> `line:col` + formatação com trecho `^~~~` (3 testes)
│   ├── lexer.rs               # Tokenização com Span em bytes UTF-8, erros precisos + 11 testes unitários
│   ├── parser/
│   │   ├── mod.rs
│   │   ├── ast.rs             # AST v0.4 (`VarType::List`, `ForSource::{Range, Iterable}`, `Stmt::AttributeIndex`, `ExprKind::{ListLit, Index}`, etc.)
│   │   └── parser.rs          # Recursive descent parser com precedência explícita e rejeição de `list<list<T>>`
│   ├── semantic/
│   │   ├── mod.rs             # `SemanticContext` (`#[derive(Debug)]`) e `analyze()`
│   │   ├── symbols.rs         # `SymbolTable` (`vars`, `blocks`, `functions: HashMap<String, FnSig>`, rejeita colisões)
│   │   ├── type_checker.rs    # Verificação estática, inferência de `[]`, pureza/mutabilidade `list:`, retorno garantido, escopo local + `console:`
│   │   └── dependency.rs      # Grafo de dependências de `let` (incluindo listas, indexação e `FnCall`) e detecção de ciclos via DFS
│   └── codegen/
│       ├── mod.rs
│       └── javascript.rs      # Emite ESModule com `state`, getters lazy, `_fn_*`, `_local_*`, `_active` (`Map`/`AbortController`), `_console` e `_list`
└── tests/
    ├── parser_tests.rs        # 17 testes de integração do parser
    ├── semantic_tests.rs      # 32 testes de integração (tipos, símbolos, listas 1D, pureza/retorno `fn`, escopo local, módulos, ciclos `let`)
    └── codegen_tests.rs       # 10 testes de integração do JS gerado
```

> **Nota de transferência:** ao copiar esta pasta para outro PC, **não é necessário copiar `target/`** (o Cargo recria tudo automaticamente).

---

## 4. Regras Arquiteturais Invioláveis (`v0.4`)

### Lexer (`src/lexer.rs`)
- `Lexer<'a>` trabalha diretamente sobre `&'a str`, avançando por `ch.len_utf8()`.
- `Span { start, end }` é sempre em **bytes UTF-8** (fatiável via `&src[span.start..span.end]`).
- `line` e `col` começam em `1` (`col` conta `char`).
- Comentários `<>` vão até o fim da linha e **não consomem `\n`** (preservam `TokenKind::Newline` e `line`/`col`).
- Strings usam aspas simples `'...'`:
  - Proibido `\n` literal dentro da string.
  - Escapes estritos aceitos: `\n`, `\t`, `\'`, `\\`. Qualquer outro escape ou escape incompleto gera `LexError`.
  - Strings não fechadas reportam linha/coluna de abertura e de EOF.
- Números IEEE 754 `f64`: rejeita `12.` (ponto sem dígito após) e `12.34.56` (múltiplos pontos), avançando antes de retornar erro para manter `Span` exato.
- Identificadores aceitam Unicode (`is_alphabetic() || '_'`, continuação `is_alphanumeric() || '_'`).
- As 26 palavras reservadas ASCII (incluindo `list` da `v0.4` e `fn`/`return` da `v0.3`): `vars`, `num`, `text`, `char`, `bool`, `list`, `let`, `attribute`, `if`, `then`, `else`, `end`, `or`, `and`, `not`, `while`, `for`, `in`, `break`, `continue`, `fn`, `return`, `load`, `kill`, `true`, `false`, além dos delimitadores/operadores especiais `[` `]` (listas e indexação), `..` (intervalo) e `->` (tipo de retorno de `fn`).

### Parser (`src/parser/`)
- Toda expressão retorna `Expr { kind: ExprKind, span: Span }`.
- Precedência: `or` < `and` < `not` (unário, associativo à direita) < comparação < `+`/`-` < `*`/`/`/`%` < unário `-` < primário.
- Loops `while (<cond>) ( ... )` e `for (<var> in <inicio>..<fim>) ( ... )` com `break` e `continue` (sem chaves `{}`).
- `parse_unary()` está integrado nos **dois lados** de `parse_factor()` (suporta `2 * -10`, `-v1`, `--x`).
- **Comparações encadeadas proibidas** (ex.: `a > b > c` ou `a or b == 0 == 1` geram `ParseError`).
- **Comparação distribuída estrita:** `Condition::Distributed { left, logic, right, op, value, span }` suporta exclusivamente `A (or|and) B <op> X`.
- **Interpolação de string sem `+`:** só gera `CallArg::Interpolated` quando há **2+ partes adjacentes** (`StringLit | Ident | LParen`). Um argumento único parentetizado como `(v1 * 2)` gera `CallArg::Expr`.
- **`if` multilinha e inline:** `parse_if` suporta tanto `if cond\n? then\n ... (else ...)? end` quanto `if cond then <stmt>` (necessário para `if hasError == true then kill:main()` em `examples/calc.txr`).
- `vars( ... )` e chamadas aceitam quebras de linha após `:`, `,` e `(`.
- **Blocos com parâmetros e escopo local (`v0.2`):** `nome(tipo: p1, tipo: p2)( ... )` é opcional e retrocompatível com `nome( ... )`; `vars(...)` dentro do corpo de bloco gera `Stmt::LocalVars`; `load:nome(arg1, arg2)` aceita lista opcional de expressões em `args` (com suporte a quebras de linha).
- **Funções puras e retorno (`v0.3`):** `fn nome( [tipo: p1, ...] ) -> tipoRetorno ( ... )` gera `TopLevelItem::FnDef(FnDef)`, `return <expr>` gera `Stmt::Return`, e `nome(args)` em posição de expressão gera `ExprKind::FnCall { name, args }` (compatível com `attribute:`, `let` e `console:printLine(...)` com ou sem interpolação).
- `parse_vars_block` clona o token retornado por `self.advance()` antes do `match` para evitar erro de borrow checker (`E0507`).

### Análise Semântica (`src/semantic/`)
- `SymbolTable::build` coleta `vars: HashMap<String, VarType>`, `blocks: HashMap<String, Vec<VarType>>` e `functions: HashMap<String, FnSig>`, rejeitando duplicatas e colisões de nome entre `vars`, `blocks` e `functions`.
- `type_checker.rs` aplica checagem estática **sem conversões implícitas**:
  - `console:read` → `text`, `readNum` → `num`, `readChar`/`readKey` → `char`, `readBool` → `bool`.
  - `check_call` recebe `expect_value: bool`: `console:print` e `console:printLine` são rejeitados se usados em posição de expressão (ex.: `attribute:t = console:printLine('hi')`).
  - Operadores de ordem (`<, <=, >, >=`) exigem `Num`. Igualdade (`==, !=`) exige tipos idênticos. Lógica (`and, or`) exige `Bool`.
- `dependency.rs` monta o grafo das fórmulas `let` (percorrendo também argumentos de `ExprKind::FnCall`), proíbe `let` dentro de `if`/`else` e loops (`while`/`for`), rejeita fórmulas `let` duplicadas para a mesma variável e detecta ciclos (diretos e indiretos) via DFS de 3 cores (`Unvisited`, `Visiting`, `Visited`).
- **Funções puras (`v0.3`):**
  - Pureza estrita dentro de `fn`: proíbe leitura/escrita de globais, `console:*`, `load:`, `kill:` e `let`; permite parâmetros (somente-leitura), `vars(...)` local (mutável, sem hoisting/shadowing), `if`/`else`, `while`, `for`, `break`, `continue`, `return` e chamadas a outras `fn` (recursão direta e indireta).
  - Retorno garantido (`stmts_always_return`): todo caminho de `fn` deve retornar valor do tipo exato `return_type`; `return` fora de `fn` é erro semântico.
- **Escopo local e parâmetros (`v0.2`):**
  - Parâmetros de bloco são somente-leitura (`attribute:` rejeitado); variáveis declaradas em `vars(...)` local são mutáveis via `attribute:` e só podem ser declaradas diretamente no corpo do bloco (proibido dentro de `if`/`while`/`for`).
  - Proibido shadowing de variáveis globais e colisões/duplicatas entre parâmetros, locais e variáveis de iteração `for`.
  - `let` não pode ter parâmetro/local como destino nem referenciá-los na expressão.
  - `load:nome(args)` valida aridade e tipo estrito de cada argumento contra `symbols.blocks[nome]`.
- `type_checker.rs` também rejeita `attribute:` em variáveis alvo de `let` ou variáveis de iteração do `for` (ambas somente-leitura), valida `while` estritamente `bool`, `for` com limites `num` sem shadowing de `vars`/parâmetro/local/loop externo e `break`/`continue` apenas dentro de loops.
- `SemanticContext` possui `#[derive(Debug)]` para permitir `unwrap_err()` nos testes.

### Codegen (`src/codegen/javascript.rs`)
- Emite `const state = { ... };` com chaves de variáveis ordenadas alfabeticamente (saída determinística).
- Fórmulas `let` são emitidas como getters lazy reativos (`get target() { return ...; }`), omitindo a chave do estado inicial.
- **Funções puras (`v0.3`):**
  - Emite `function _fn_nome(_local_p1, ...) { ... }` síncrona (sem `async`, sem `_active` e sem `_ctrl`); `FnCall` emite `_fn_nome(...)` e `Return` emite `return ...;`.
- **Blocos parametrizados, escopo local e `AbortController` (`v0.2` / `v0.3`):**
  - `_active = new Map()` mapeia `nome -> AbortController`; `_block_nome` cria `const _ctrl = new AbortController(); _active.set("nome", _ctrl);` e limpa no `finally` com `if (_active.get("nome") === _ctrl) _active.delete("nome");`.
  - Emite `async function _block_nome(_local_p1, _local_p2) { ... }` e `let _local_x = <default>;` para cada variável local (reiniciadas a cada chamada).
  - `attribute:` usa `var_ref(target, locals)` para emitir `_local_x = ...;` ou `state.x = ...;`.
  - `load:nome(args)` → `await _block_nome(args);` com guarda idempotente por nome `if (_active.has("nome")) return;` e checagem cooperativa `if (_ctrl.signal.aborted) return;` após `await` e no topo de loops `while`/`for`.
  - `kill:nome()` → `_active.get("nome")?.abort(); _active.delete("nome");` (+ ` return;` se for o bloco atual).
  - Leituras `_console.read*`/`readKey` dentro de blocos recebem `_ctrl.signal` e encerram a espera imediatamente quando abortadas.
- Runtime `_console` embutido:
  - Usa `import { createInterface } from "node:readline"` com fila de linhas (`_lineQueue` / `_lineWaiters`) em `_question()`.
  - **Motivo histórico importante:** `node:readline/promises` travava com `Warning: Detected unsettled top-level await` (exit code `13`) no Node.js v26.10.0 quando múltiplas linhas chegavam no mesmo chunk via stdin canalizado (piped). A fila resolve TTY interativo e stdin canalizado sem dependências externas.
  - `readKey()` em TTY pausa `_rl`, usa `setRawMode(true)` (tratando `\u0003` com `process.exit(0)` conforme `SPEC.md §6`) e chama `_rl.resume()` após restaurar `wasRaw`; sem TTY, lê a próxima linha da fila e retorna o primeiro caractere (`""` em EOF).
- `escape_template` escapa `\\`, `` ` ``, `${`, `\n` e `\t`.

---

## 5. Como Rodar e Validar no Outro PC

```bash
# 1. Rodar todos os testes (unitários + integração)
cargo test

# 2. Compilar o exemplo calc.txr para dist/calc.mjs
cargo run -- examples/calc.txr

# 3. Executar o JS gerado (Node.js ou Bun)
node dist/calc.mjs
# ou:
bun dist/calc.mjs
```

### Testes rápidos de regressão (stdin canalizado)
- Caminho feliz: enviar `10\n2\nk\n` → deve sair com código `0`, exibir `Result of 10 / 2 = 5`, `Press any key to exit...` e `You pressed: k`.
- Caminho de erro + `kill:main()`: enviar `10\n0\n` → deve sair com código `0`, exibir `Error: values cannot be 0.` e **não** exibir `Press any key to exit...`.

### Dica para Windows
Se o outro PC não tiver Visual Studio C++ Build Tools / `link.exe` / Windows SDK instalados, use o toolchain GNU autossuficiente (já inclui MinGW/linker):
```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
rustup default stable-x86_64-pc-windows-gnu
```

---

## 6. Débitos Técnicos / Pontos de Atenção Resolvidos

Todos os débitos técnicos da `v0.1` foram resolvidos em 25/12/2026:
1. ~~`attribute:` em alvo de `let`~~ — **resolvido** em `src/semantic/type_checker.rs` e `SPEC.md §3.1`.
2. ~~`let` duplicado / `let` dentro de `if`~~ — **resolvido** em `src/semantic/dependency.rs` e `SPEC.md §3.2`.
3. ~~Mensagens de erro semântico~~ — **resolvido** via `src/diagnostics.rs` (`linha:coluna` + trecho com `^~~~`), usado em `src/main.rs` para erros léxicos, sintáticos e semânticos.
4. ~~`kill:` de outro bloco sem cancelamento real~~ — **resolvido na `v0.3`** em `src/codegen/javascript.rs` e `SPEC.md §1` via `_active = new Map()` com `AbortController`, propagação de `_ctrl.signal` em `_console.read*`/`readKey` e checagem cooperativa após `await` e no topo de loops.
5. ~~CLI `trix run`~~ — **resolvido** em `src/main.rs` (`trix run <arquivo.txr> [saida.mjs]`, usa `node` com fallback para `bun`).
6. ~~`readKey` em TTY seguido de outra leitura~~ — **resolvido** em `src/codegen/javascript.rs` (`_rl.resume()` no `onData`).

---

## 7. Roadmap Sugerido (100% com apoio de IA)

| Versão | Escopo | Status / Estimativa |
| --- | --- | --- |
| **v0.2** | Loops (`while` / `for`), `not` e `%`, blocos com parâmetros e escopo local, travas `let` vs `attribute:`, erros com linha/coluna + trecho, `trix run` | **Concluída** |
| **v0.3** | Cancelamento real em `kill:` via `AbortController`, funções puras tipadas (`fn`/`return`/`->`) com recursão e retorno garantido | **Concluída** |
| **v0.4** | Listas tipadas 1D (`list<T>`), módulo nativo síncrono `list:`, indexação segura com `RangeError`, `for-in` sobre listas e `README.md` | **Concluída** |
| **v0.5 / v1.0** | `struct`/objetos, múltiplos arquivos `.txr`, tratamento de erros, interop JS/npm tipada, stdlib básica (`file:`, `http:`, `json:`, `math:`, `time:`), extensão VS Code, LSP em Rust (`tower-lsp`), source maps e `trix fmt` | **Próximos passos** |

---

## 8. Como a Próxima IA Deve Trabalhar Neste Projeto

1. **Leia `SPEC.md` antes de qualquer mudança** na gramática, tipos, operadores ou runtime.
2. **Atualize `SPEC.md` primeiro** ao desenhar novas features da `v0.2+`, mantendo as regras sem ambiguidade.
3. **Preserve `cargo test` 100% verde e sem warnings** após cada alteração.
4. **Adicione testes automatizados** (unitários/integração e, quando aplicável, execução real do `.mjs` gerado no Node.js ou Bun) para toda feature ou correção de bug.
5. **Priorize interoperabilidade com JS/npm** para acelerar a utilidade prática da linguagem sem reescrever o ecossistema do zero.
6. **Não adicione dependências externas desnecessárias** ao `Cargo.toml` no núcleo do compilador (a menos que seja realmente justificado, como `tower-lsp` para o LSP futuro).
7. **Siga o fluxo fixo de Git, versionamento e push** descrito na seção `§9` abaixo.

---

## 9. Fluxo Fixo de Git, Versionamento e GitHub

A IA deve gerenciar versionamento, commits e push para `origin main` (`https://github.com/F4R0F4/Trix.git`) como parte fixa do fluxo de trabalho:

1. **Gatilho:** sempre que uma feature, correção ou etapa estiver concluída e verificada (`cargo test` passando com **0 erros e 0 warnings**).
2. **Commit semântico:** executar `git add` apenas dos arquivos relevantes (respeitando `.gitignore`) e criar commit no padrão **Conventional Commits** (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`).
3. **Versionamento e tags:**
   - **Mudança menor / fix / docs:** apenas commit e `git push origin main`.
   - **Feature ou milestone fechada (ex.: `v0.4.0`, `v0.4.1`):** atualizar `version` no `Cargo.toml` (SemVer), atualizar `AI_CONTEXT.md`, commitar, criar tag anotada (`git tag -a vX.Y.Z -m "..."`) e rodar `git push origin main --tags`.
4. **Segurança:** nunca commitar se `cargo test` falhar, nunca usar `git push --force` e nunca sobrescrever histórico sem pedido explícito do usuário.
5. **Credenciais:** se `git push` falhar por falta de autenticação (sempre usar `GIT_TERMINAL_PROMPT=0` para evitar travamento interativo), avisar o usuário ao final com o commit/tag já prontos localmente.
