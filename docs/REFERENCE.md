# Trix `v1.9.0` — Referência Rápida da Linguagem

Fonte da verdade: compilador Rust `v1.9.0` ([SPEC.md](../SPEC.md)). Sem `{}`, sem `;`, blocos com `(...)`.

---

## 1. Modelo Mental em 5 Pontos

1. **Arquivo e saída:** código-fonte `.txr` compilado por um compilador Rust (zero deps) para um **único bundle JavaScript ESModule (`.mjs`)** com **tree-shaking do runtime** para Node.js, Bun ou **navegador puro (`--target=web`)**.
2. **Tipagem estática estrita:** toda variável tem tipo explícito em `vars(...)`; **zero coerção implícita** (`num`, `text`, `char`, `bool`, `list<T>`, `map<K, V>`, `struct`).
3. **Reatividade lazy (`let`):** `let (expr = destino)` cria um getter JS reavaliado a cada leitura, com detecção estática de ciclos; alvos de `let` são somente-leitura.
4. **Ciclo de vida de blocos (`load:` / `kill:`):** blocos são camadas assíncronas idempotentes por nome (`_active: Map<nome, AbortController>`); `kill:alvo()` aborta operações `await` pendentes cooperativamente.
5. **Funções puras (`fn`):** funções síncronas isoladas em escopo local (sem acesso a globais nem I/O), com retorno garantido em todo caminho e recursão livre — seguras dentro de `let`.

---

## 2. Léxico & Sintaxe Base

- **Comentários:** `<>` até o fim da linha (não existe comentário em bloco).
- **Strings:** somente **aspas simples `'...'`**, sem `\n` literal. Escapes aceitos: `\n`, `\t`, `\'`, `\\`.
- **Interpolação (em `console:print` / `console:printLine` e nos argumentos de conteúdo/CSS de `dom:`):**
  - Junte 2+ partes adjacentes separadas por espaço: `'Total: ' total ' itens'`.
  - **Obrigatório usar parênteses** para expressões, chamadas de `fn` e acessos encadeados: `'Dobro: ' (v1 * 2)`, `'Badge: ' (format(x))`.
  - Módulos `list:`, `map:` e `text:` funcionam diretamente em interpolação (`'len=' list:len(xs)`, `'keys=' map:len(m)`).
  - Em `dom:`, interpolação é aceita em `setHtml(sel, html)`, `setText(sel, val)`, `appendHtml(sel, html)`, `appendCss(css)` e `setCss(id, css)` (apenas no argumento de conteúdo/CSS; seletores, `id`, `event`, `cls`, `selectors` e `setValue` rejeitam interpolação com `E037`).
  - Um único argumento entre parênteses (ex.: `console:printLine((v1 * 2))`) é expressão, não interpolação.
- **Números:** IEEE 754 `f64` (`0`, `42`, `3.14`). Rejeita `12.` e `12.34.56`; aceita `0..10` e `0.5..10.5`.
- **Identificadores:** Unicode (`is_alphabetic() || '_'` seguido de `is_alphanumeric() || '_'`).
- **Delimitadores / símbolos especiais:** `( )` `[ ]` `:` `,` `.` `..` `->` `|` `=` `==` `!=` `<` `<=` `>` `>=` `+` `-` `*` `/` `%`.

### As 34 Palavras Reservadas

| Categoria | Palavras |
| --- | --- |
| Estrutura / Declaração | `vars`, `struct`, `fn`, `return`, `import`, `extern`, `async`, `let`, `attribute` |
| Tipos | `num`, `text`, `char`, `bool`, `list`, `map` |
| Fluxo / Erros | `if`, `then`, `else`, `end`, `while`, `for`, `in`, `break`, `continue`, `try`, `catch`, `throw` |
| Lógicos / Ciclo / Literais | `or`, `and`, `not`, `load`, `kill`, `true`, `false` |

> `as` é contextual (usado apenas em `extern '<specifier>' as <alias> (...)`). `console`, `math`, `json`, `convert`, `file`, `time`, `http` e `dom` são nomes de módulo (não reservados). `list`, `map` e `text` são reservadas e também aceitas como módulo quando seguidas de `:`.

---

## 3. Sistema de Tipos

| Tipo Trix | Equivalente JS | Valor padrão | Notas |
| --- | --- | --- | --- |
| `num` | `number` (`f64`) | `0` | Única opção numérica (inteiros e floats) |
| `text` | `string` | `""` | UTF-8 |
| `char` | `string` (len ≤ 1) | `""` | Retornado por `readChar`/`readKey`; compatível só com `char` |
| `bool` | `boolean` | `false` | Literais `true`, `false` |
| `list<T>` | `Array<T>` | `[]` | Recursivo: `T` pode ser escalar, `struct`, `list<U>` ou `map<K, V>` |
| `map<K, V>` | `Map<K, V>` | `new Map()` | `K` primitivo (`num\|text\|char\|bool`); `V` qualquer tipo válido |
| `Nome` (`struct`) | `Object` | `_default_Nome()` | Campos escalares, `list<T>`, `map<K, V>` ou outra `struct` (sem ciclos) |

### Listas (`list<T>`) e Mapas (`map<K, V>`)
```trix
vars(
  list<list<num>>: matrix
  map<text, num>: scores
)
attribute:matrix = [[1, 2], [3, 4]]
attribute:matrix[1][0] = 99       <> indexação/escrita encadeada; RangeError se fora dos limites
attribute:scores = map('a' = 10, 'b' = 20)
attribute:scores = map()          <> map() vazio exige tipo esperado no contexto
attribute:scores['c'] = 30        <> define/atualiza entrada
```
- **Leitura em lista:** `xs[i]` exige `i: num`, retorna `T` (`RangeError` se `!Number.isInteger(i) || i < 0 || i >= len`).
- **Leitura em mapa:** `m[k]` exige `k: K`, retorna `V` (`RangeError` se chave ausente; use `map:getOr(m, k, fallback)` para leitura segura).
- **Chaves de mapa:** apenas tipos primitivos (`num`, `text`, `char`, `bool`); `list`/`struct`/`map` como chave gera `E031`.

### Registros (`struct`)
```trix
struct User(
  text: name
  num: age
  list<text>: tags
)
attribute:u = User(name = 'Ana', age = 25, tags = [])  <> usa '=', todos os campos obrigatórios
attribute:u = User()                                   <> construtor padrão (_default_User())
attribute:u.age = 26                                   <> escrita em campo
attribute:users[0].tags[0] = 'core'                    <> caminho encadeado
```
- Ordem dos campos no literal é livre; campos duplicados, ausentes ou desconhecidos são erro semântico.
- Definições cíclicas (`Node -> Node`, `A -> B -> A`) são proibidas em tempo de compilação.
- `list<T>` e `struct` têm **semântica por referência** em JS; cada `vars(...)` ou `Nome()` chama `_default_Nome()` gerando novas instâncias de arrays/objetos internos.
- Nomes de `struct`, `fn`, blocos e `vars` globais não podem colidir entre si.

---

## 4. Variáveis, Escopo e Reatividade

### `vars(...)` — Global vs Local
```trix
vars(
  num: a, b, total
  text: label
)
```
- **Global:** no nível superior (`state.*`).
- **Local:** diretamente no corpo de um bloco ou `fn` (`_local_*`, reiniciado a cada execução).
- **Sem hoisting:** declare antes de usar. **Proibido** dentro de `if`, `else`, `while`, `for`, `try` e `catch`.

### `attribute:` (mutação obrigatória)
```trix
attribute:a = 10
attribute:u.age = 20
attribute:xs[0] = 5
```
- Não existe `x = 10` solto; toda atribuição usa `attribute:`.
- Proibido em: alvos de `let`, parâmetros de bloco/`fn`, variável de iteração `for` e `err` do `catch`.

### `let (expr = destino)` (fórmula reativa lazy)
```trix
let (v1 / v2 = result)
let (add(v1, v2) = sum)
let (list:len(items) = count)
```
- Avaliada da esquerda para a direita quando `destino` é lido (getter JS em `state`).
- **Alvo único e somente-leitura** (`attribute:` no alvo e dois `let` para o mesmo alvo dão erro).
- **Escopo:** apenas no nível superior ou corpo direto de bloco. **Proibido** dentro de `if`/`else`, `while`/`for`, `try`/`catch` e `fn`.
- **Somente globais e expressões puras/síncronas:** não pode apontar nem referenciar locais/parâmetros; proíbe `console:`, `file:`, `time:`, `http:`, `dom:`, módulos `extern` e mutadores de `list:` (`push`, `pop`, `removeAt`, `clear`) e `map:` (`set`, `remove`, `clear`).
- **Detecção de ciclos (DFS 3-cores):** detecta ciclos diretos e indiretos, inclusive através de argumentos de `fn`, listas e campos de `struct`.

### Regras de Escopo e Shadowing (`v1.0.1`)

| Contexto | Pode colidir com `vars` global? | Pode colidir com local no mesmo escopo? | Mutável? |
| --- | --- | --- | --- |
| Parâmetro de bloco | Não | Não | Não |
| `vars(...)` local de bloco | Não | Não | Sim |
| `for` / `catch` em bloco | Não | Não | Não |
| Parâmetro de `fn` pura | **Sim (isolada)** | Não | Não |
| `vars(...)` local de `fn` | **Sim (isolada)** | Não | Sim |
| `for` / `catch` em `fn` | **Sim (isolada)** | Não | Não |

---

## 5. Operadores e Precedência

Da **maior** para a **menor** precedência:

| Prior. | Operadores | Assoc. | Tipos (entrada → saída) |
| --- | --- | --- | --- |
| 1 | Literais, `(expr)`, `fn(...)`, `mod:acao(...)`, `.campo`, `[idx]` | Esq. | Conforme símbolo |
| 2 | `-` (unário) | Dir. | `num → num` |
| 3 | `*`, `/`, `%` | Esq. | `(num, num) → num` |
| 4 | `+`, `-` | Esq. | `(num, num) → num` |
| 5 | `==`, `!=`, `<`, `<=`, `>`, `>=` | **Sem encadear** | `==`/`!=`: `(T, T) → bool`; ordem: `(num, num) → bool` |
| 6 | `not` (unário) | Dir. | `bool → bool` |
| 7 | `and` | Esq. | `(bool, bool) → bool` |
| 8 | `or` | Esq. | `(bool, bool) → bool` |

- **Comparação encadeada proibida:** `a > b > c` e `a == b == c` geram erro de parse.
- **Comparação distribuída (estrita):** `A (or|and) B <op> X` equivale a `(A <op> X) (||/&&) (B <op> X)` (ex.: `if v1 or v2 == 0 then`).
- **Divisão e resto por zero (`/` e `%`):** seguem IEEE 754 do JS (`Infinity`, `-Infinity`, `NaN`; `%` preserva sinal do dividendo: `-7 % 2 == -1`).

---

## 6. Estrutura, Blocos e Controle de Fluxo

### Blocos, Ciclo de Vida e Pipe (`|`)
```trix
greet(text: name, num: times)(
  vars(num: i)
  console:printLine(name ' x' times)
)
load:greet('Ana', 2) | kill:main()
```
- `main(...)` é um bloco nomeado comum; o ponto de entrada é a instrução de topo `load:main()`.
- `load:nome(args)`: idempotente por nome do bloco (`_active`). Chamadas recursivas diretas/indiretas para um bloco ativo são ignoradas.
- `kill:nome()`: sem argumentos; aborta `_active.get("nome")?.abort()`. No bloco atual, retorna imediatamente; entre blocos, propaga `signal` para `console:read*`/`file:*`/`time:sleep`/`http:*`/`dom:waitEvent`/`dom:waitClick` e verifica `if (_ctrl.signal.aborted) return;` após `await`, condições assíncronas de `if`/`while`, no topo de loops e no início do `catch`.
- Pipe `|`: encadeia statements sequencialmente na mesma linha.

### Módulos Multi-Arquivo (`import`)
```trix
import './models.txr'
import './sub/utils.txr'
```
- Somente nível superior; caminhos relativos ao arquivo que importa.
- Suporta imports transitivos e grafos em diamante (deduplicados por caminho canônico).
- Ciclos (`a.txr -> b.txr -> a.txr`) geram erro de compilação com a cadeia do ciclo.
- Compartilha `struct`, `fn`, blocos e `vars(...)` globais em um **único bundle `.mjs`**.
- **Proibido** ter instruções executáveis de topo (`load:main()`, `attribute:`, `console:*`) em arquivos importados.

### Funções Puras (`fn` e `return`)
```trix
fn clamp(num: x, num: lo, num: hi) -> num (
  if x < lo then return lo
  else if x > hi then return hi
  else return x
  end
)
```
- Aceita 0+ parâmetros tipados (`fn answer() -> num ( return 42 )`) e recursão direta/indireta.
- **Pureza estrita:** proibido ler/escrever globais, chamar `console:`/`file:`/`time:`/`http:`/`dom:`, usar `load:`/`kill:` ou declarar `let`. Permitido `list:`/`map:`/`math:`/`text:`/`json:`/`convert:`, `try`/`catch`/`throw`, loops e mutar apenas `vars(...)` locais da própria `fn`.
- **Retorno garantido:** todo caminho deve terminar em `return <expr>` (tipo exato) ou `throw <text>`. `if`/`else if`/`else` e `try`/`catch` garantem retorno somente se todos os ramos garantirem. `while`/`for` são conservadores (não garantem retorno sozinhos).

### Condicionais (`if` / `else if` / `else` / `end`)
```trix
if x == 0 then kill:main()                   <> inline (sem end)

if n < 0 then                                <> multilinha com else if (único end)
  console:printLine('neg')
else if n == 0 then
  console:printLine('zero')
else
  console:printLine('pos')
end
```
- Condição estritamente `bool`. `else` seguido de quebra de linha + `if` mantém `end` aninhado retrocompatível.

### Loops (`while`, `for`, `break`, `continue`)
```trix
while (running) (
  if stop then break
)
for (i in 0..10) (        <> semiaberto [0, 10), i: num somente-leitura
  if i % 2 == 0 then continue
)
for (item in items) (     <> item: T somente-leitura inferido de list<T>
  console:printLine(item)
)
```
- Condição de `while` estritamente `bool`; limites de `0..10` (`num`) avaliados uma única vez antes do loop.
- `break` e `continue` permitidos apenas dentro de loops.

### Erros (`try` / `catch` / `throw`)
```trix
try (
  throw 'falha'
) catch (err) (           <> err: text somente-leitura
  console:printLine(err)
)
```
- `throw <expr>` exige `text` (emite `throw new Error(<expr>);`). Em blocos, se `<expr>` contiver chamada assíncrona, checa `if (_ctrl.signal.aborted) return;` antes de lançar.
- `catch (err)` extrai `raw instanceof Error ? raw.message : String(raw)`. Em blocos, aborto ativo sai limpo sem entrar no corpo do `catch`.

---

## 7. Biblioteca Padrão (Tabela Completa)

| Módulo:Ação | Assinatura | Retorno | Sync/Async | `fn`/`let` | Notas / Erros em runtime |
| --- | --- | --- | --- | --- | --- |
| `console:print(...)` | args interpoláveis | void | Async | Não / Não | Sem quebra de linha; proibido em expr |
| `console:printLine(...)` | args interpoláveis | void | Async | Não / Não | Com quebra de linha; proibido em expr |
| `console:read(prompt?)` | `text?` | `text` | Async | Não / Não | `trim()`; `""` em EOF/abort |
| `console:readNum(prompt?)` | `text?` | `num` | Async | Não / Não | Aceita `,`/`.`; repete se inválido; `0` em abort |
| `console:readChar(prompt?)` | `text?` | `char` | Async | Não / Não | 1º char após `trim()`; `""` em vazio/abort |
| `console:readBool(prompt?)` | `text?` | `bool` | Async | Não / Não | `y/yes/s/sim/true/1` ou `n/no/nao/não/false/0` |
| `console:readKey(prompt?)` | `text?` | `char` | Async | Não / Não | Raw mode em TTY (`Ctrl+C` exit 0); fallback linha |
| `list:len(xs)` | `(list<T>)` | `num` | Sync | Sim / Sim | Puro |
| `list:slice(xs, a, b)` | `(list<T>, num, num)` | `list<T>` | Sync | Sim / Sim | Puro; retorna nova cópia `[a, b)` |
| `list:concat(a, b)` | `(list<T>, list<T>)` | `list<T>` | Sync | Sim / Sim | Puro; exige mesmo `T` |
| `list:push(xs, val)` | `(mut list<T>, T)` | void | Sync | Só local / Não | Mutador; aceita caminho mutável (`u.tags`) |
| `list:pop(xs)` | `(mut list<T>)` | `T` | Sync | Só local / Não | Mutador; `RangeError` se vazia |
| `list:removeAt(xs, idx)` | `(mut list<T>, num)` | `T` | Sync | Só local / Não | Mutador; `RangeError` se índice inválido |
| `list:clear(xs)` | `(mut list<T>)` | void | Sync | Só local / Não | Mutador; esvazia in-place |
| `map:len(m)` | `(map<K, V>)` | `num` | Sync | Sim / Sim | Puro; número de pares chave-valor |
| `map:has(m, k)` | `(map<K, V>, K)` | `bool` | Sync | Sim / Sim | Puro; verifica existência da chave |
| `map:getOr(m, k, fallback)` | `(map<K, V>, K, V)` | `V` | Sync | Sim / Sim | Puro; retorna valor ou `fallback` se ausente |
| `map:keys(m)` | `(map<K, V>)` | `list<K>` | Sync | Sim / Sim | Puro; chaves em ordem de inserção |
| `map:values(m)` | `(map<K, V>)` | `list<V>` | Sync | Sim / Sim | Puro; valores em ordem de inserção |
| `map:set(m, k, val)` | `(mut map<K, V>, K, V)` | void | Sync | Só local / Não | Mutador; insere ou atualiza; aceita caminho mutável |
| `map:remove(m, k)` | `(mut map<K, V>, K)` | `bool` | Sync | Só local / Não | Mutador; aceito como stmt ou expr; `true` se existia |
| `map:clear(m)` | `(mut map<K, V>)` | void | Sync | Só local / Não | Mutador; esvazia in-place |
| `math:abs/floor/ceil/round/sqrt(x)` | `(num)` | `num` | Sync | Sim / Sim | Puro (`Math.*`) |
| `math:min/max/pow(a, b)` | `(num, num)` | `num` | Sync | Sim / Sim | Puro (`Math.*`) |
| `text:len(s)` | `(text)` | `num` | Sync | Sim / Sim | Puro (`.length`) |
| `text:upper/lower/trim(s)` | `(text)` | `text` | Sync | Sim / Sim | Puro |
| `text:contains(s, sub)` | `(text, text)` | `bool` | Sync | Sim / Sim | Puro (`.includes`) |
| `text:replace(s, from, to)` | `(text, text, text)` | `text` | Sync | Sim / Sim | Puro (`.replaceAll`) |
| `text:split(s, sep)` | `(text, text)` | `list<text>` | Sync | Sim / Sim | Puro |
| `text:join(parts, sep)` | `(list<text>, text)` | `text` | Sync | Sim / Sim | Puro |
| `json:stringify(val)` | `(T)` | `text` | Sync | Sim / Sim | Puro; escalar, `list<T>`, `map<text, V>` ou `struct` (`K != text` → `E031`) |
| `json:parse(raw)` | `(text)` | `T` (contexto) | Sync | Sim / Sim | Exige tipo esperado; aceita `map<text, V>` (`K != text` → `E031`); `TypeError`/`SyntaxError` |
| `convert:toText(val)` | `(num\|bool\|char\|text)` | `text` | Sync | Sim / Sim | Puro (`String(val)`) |
| `convert:toNum(val)` | `(text\|bool)` | `num` | Sync | Sim / Sim | Puro; `,` ou `.`; `true→1`/`false→0`; `Error` se vazio ou inválido |
| `convert:toBool(val)` | `(num\|text)` | `bool` | Sync | Sim / Sim | Puro; `0→false`; `true/1/s/sim/y/yes` ou `false/0/n/nao/não/no`; `Error` se inválido |
| `file:read(path)` | `(text)` | `text` | Async | Não / Não | UTF-8 (`node:fs/promises`); `""` em abort |
| `file:write(path, content)` | `(text, text)` | void | Async | Não / Não | Sobrescreve UTF-8; proibido em expr |
| `file:append(path, content)` | `(text, text)` | void | Async | Não / Não | Acrescenta UTF-8; proibido em expr |
| `file:exists(path)` | `(text)` | `bool` | Async | Não / Não | `fs.access`; `false` se inexistente/abort |
| `time:now()` | `()` | `num` | **Sync** | Não / Não | Impuro (`Date.now()`) |
| `time:sleep(ms)` | `(num)` | void | Async | Não / Não | Proibido em expr; `clearTimeout` no abort |
| `http:get(url)` | `(text)` | `text` | Async | Não / Não | `fetch` + `signal`; `Error` se `!res.ok` |
| `http:post(url, body)` | `(text, text)` | `text` | Async | Não / Não | `text/plain; charset=utf-8`; `Error` se `!res.ok` |
| `http:postJson(url, body)` | `(text, text)` | `text` | Async | Não / Não | `application/json`; `Error` se `!res.ok` |
| `dom:setHtml(sel, html)` | `(text, text\|interp)` | void | Sync | Não / Não | Somente `--target=web` (`E039` em `node`); `el.innerHTML` |
| `dom:setText(sel, val)` | `(text, text\|interp)` | void | Sync | Não / Não | Somente `--target=web`; `el.textContent` |
| `dom:appendHtml(sel, html)` | `(text, text\|interp)` | void | Sync | Não / Não | Somente `--target=web`; `insertAdjacentHTML("beforeend", ...)` |
| `dom:appendCss(css)` | `(text\|interp)` | void | Sync | Não / Não | Somente `--target=web`; injeta `<style>` deduplicado no `<head>` |
| `dom:setCss(id, css)` | `(text, text\|interp)` | void | Sync | Não / Não | Somente `--target=web`; cria/atualiza `<style data-trix-css="...">` |
| `dom:remove(sel)` | `(text)` | void | Sync | Não / Não | Somente `--target=web`; remove elemento se existir |
| `dom:value(sel)` | `(text)` | `text` | Sync | Não / Não | Somente `--target=web`; lê `el.value` (`""` se ausente) |
| `dom:setValue(sel, val)` | `(text, text)` | void | Sync | Não / Não | Somente `--target=web`; define `el.value` (sem interpolação) |
| `dom:addClass(sel, cls)` | `(text, text)` | void | Sync | Não / Não | Somente `--target=web`; `el.classList.add` |
| `dom:removeClass(sel, cls)` | `(text, text)` | void | Sync | Não / Não | Somente `--target=web`; `el.classList.remove` |
| `dom:waitEvent(sel, ev)` | `(text, text)` | `text` | Async | Não / Não | Somente `--target=web`; aguarda evento com `AbortController` (`""` se ausente/abortado) |
| `dom:waitClick(selectors)` | `(list<text>)` | `text` | Async | Não / Não | Somente `--target=web`; resolve 1º seletor clicado e limpa os demais listeners |

> Módulos `list:`, `map:`, `math:`, `text:`, `json:`, `convert:`, `file:`, `time:` e `http:` **rejeitam argumentos interpolados** (`CallArg::Interpolated`). Em `dom:`, apenas o argumento de conteúdo/CSS de `setHtml`, `setText`, `appendHtml`, `appendCss` e `setCss` aceita interpolação.

---

## 8. CLI e Formatador (`trix`)

| Comando | Ação |
| --- | --- |
| `trix build <arq.txr> [saida.mjs] [--target=node\|--target=web] [--wasm] [--no-sourcemap]` | Compila (com imports, tree-shaking, Source Map v3 `.mjs.map` e acelerador `.wasm` opcional) para bundle único (padrão `dist/<stem>.mjs`, alvo padrão `node`) |
| `trix <arq.txr> [saida.mjs] [--target=node\|--target=web] [--wasm] [--no-sourcemap]` | Alias retrocompatível para `trix build` |
| `trix run <arq.txr> [saida.mjs] [--wasm] [--no-sourcemap]` | Compila (`--target=node`, opcionalmente com `--wasm`) e executa via `node --enable-source-maps` (fallback `bun`), herdando `stdio` |
| `trix dev <arq.txr> [--port <n>] [--wasm] [--no-sourcemap]` | Inicia servidor HTTP local (`127.0.0.1`, padrão `3000`) com `--target=web`, emissão de `.mjs.map` (e `.wasm` com MIME `application/wasm` quando `--wasm`), watch de `.txr`/`.html`/`.css` e live reload via SSE (`/__trix_events`) |
| `trix lsp` | Inicia o servidor LSP oficial (`trix-lsp`, localizado ao lado de `trix` ou no `PATH`) via `stdio` |
| `trix desktop <arq.txr> [--title "..."] [--width 1024] [--height 720] [--wasm]` | Abre o app em janela desktop nativa (`trix-desktop`) via WebView com protocolo `trix://` e ponte IPC `window.trixDesktop` |
| `trix package <arq.txr> [--name "..."] [--title "..."] [--width 1024] [--height 720] [--out <dir>] [--target appimage\|dir] [--wasm]` | Empacota o projeto como aplicativo desktop nativo distribuível (`--target dir` ou `.AppDir`/`.AppImage` no Linux, via `trix-desktop --package`) |
| `trix check [--target=node\|--target=web] <arq.txr>` | Valida loader + semântica (incluindo compatibilidade de alvo `E039`) sem emitir `.mjs` |
| `trix check --json [--target=node\|--target=web] <arq.txr>` | Mesmo que `check`, emitindo apenas JSON estruturado em `stdout` (`ok`, `file`, `diagnostics`) |
| `trix fmt <arq.txr>` | Formata in-place (só reescreve se mudou) |
| `trix fmt --check <arq.txr>` | Exit 1 se não estiver formatado (uso em CI) |
| `trix fmt --stdin` | Lê de `stdin`, escreve formatado em `stdout`; erro vai **só** em `stderr` (exit 1) |
| `trix -V` / `--version` | Exibe `trix <versão>` (`CARGO_PKG_VERSION`) |
| `trix -h` / `--help` | Exibe ajuda de uso |

**Regras do `trix fmt`:** valida sintaxe via `Lexer` + `Parser` antes de formatar; indentação de **2 espaços** (parênteses, `if`/`else if`/`else`/`end`, `) catch (err) (`, `greet(...)(`); preserva comentários `<>` e strings `'...'`; normaliza `\r\n` → `\n` e espaços extras; máx. 1 linha em branco consecutiva; `\n` final; idempotente (`fmt(fmt(s)) == fmt(s)`).

### Arquitetura Workspace, Acelerador WebAssembly (`trix-wasm`), LSP, Desktop e Empacotamento (`v1.4.0`–`v1.9.0`)

- **Cargo Workspace (raiz zero-dep):** o repositório usa `[workspace] members = [".", "crates/trix-lsp", "crates/trix-desktop", "crates/trix-wasm"]`. O compilador `trix` na raiz e o acelerador `crates/trix-wasm` permanecem **100% livres de dependências externas**, enquanto `crates/trix-lsp` concentra as dependências LSP (`lsp-server`, `lsp-types`, `serde`, `serde_json`) e `crates/trix-desktop` concentra a casca WebView (`tao`, `wry`, `serde`, `serde_json`). Todo o workspace compila com **0 warnings** em `cargo clippy --workspace --all-targets -- -D warnings` (`v1.9.0`).
- **Acelerador WebAssembly v1 Opt-in (`--wasm` / `crates/trix-wasm`, `v1.8.0`–`v1.9.0`):**
  - Compilador WebAssembly v1 em Rust puro (zero deps) que analisa funções puras `fn` da AST e compila automaticamente funções escalares (`num`/`bool`) **e funções com `list<num>` e `struct` escalar** para `<saida>.wasm`, preservando fallback transparente para JS nas demais funções (`text`, `map`, `list<T>` não-`num`, `struct` com campos não-escalares, `try`/`throw`).
  - **Memória Linear Wasm (`v1.9.0`):** quando pelo menos uma função elegível usa `list<num>` ou `struct` escalar (`num`/`bool`, alinhado a 8 bytes), o módulo emite sob demanda `Import` (`env.oob () -> ()` lançando `RangeError`), `Memory` (1 página inicial, exportada como `"memory"`), `Global` (`__heap_ptr = 16`) e helpers internos (`__trix_alloc` com `memory.grow` automático, `__trix_reset_heap`, `__trix_list_new`/`push`/`get`/`set`). Suporta `[]`, `[...]`, `list:len`, `list:push`, `xs[i]` (leitura/escrita com checagem estrita de `RangeError`), `for (x in xs)` (com releitura segura de `len`/`data_ptr` em realloc), construtores `Struct(k = v)` / `Struct()` (zerando campos omitidos) e acesso/mutação de campos. A ponte JS ↔ Wasm usa `DataView` fresco após cada chamada, sincroniza parâmetros mutáveis de volta ao JS, preserva identidade de retorno, controla reentrância (`_wasmDepth`) e reseta o heap em `finally` — funcionando em Node.js, Bun e `--target=web` standalone (Base64 + `atob`, sem `Buffer.from`/`node:*`, preservando Source Maps v3 exatos). Módulos puramente escalares não emitem `Import`/`Memory`/`Global`.
  - **Otimizações `v1.8.2`:** *fast-paths* seguros para `%` (`a % b == 0` / `!= 0`, divisores constantes finitos incluindo potências de 2), análise `u32_ranges` emitindo `i32.rem_u` nativo em laços `for` numéricos com limites inteiros provados e *constant folding* estritamente finito — mantendo 100% de paridade `Object.is` com JavaScript (`NaN`, `Infinity`, `-0`, negativos, decimais e `% 0`).
  - O `.mjs` gerado instancia o módulo `.wasm` uma única vez no topo (`node:fs` em `--target=node`, Base64 standalone / `WebAssembly.instantiate` em `--target=web`) e delega cada função acelerada diretamente para `_wasmExports.<fn>` (ou wrapper da ponte JS ↔ Wasm quando usa memória linear).
  - Disponível em `trix build --wasm`, `trix run --wasm`, `trix dev --wasm` (servindo `.wasm` com `Content-Type: application/wasm`), `trix desktop --wasm` e `trix package --wasm` (incluindo `.wasm` em `resources/dist/`).
- **Otimizações no Codegen JS Padrão (`v1.8.0`):**
  - Chamadas `math:*` simples são emitidas diretamente como `Math.floor`, `Math.ceil`, `Math.round`, `Math.abs`, `Math.sqrt`, `Math.min`, `Math.max`, `Math.pow`, `Math.sin`, `Math.cos`, `Math.tan`, `Math.log` (sem passar por wrapper `_math`), e expressões aritméticas/lógicas com literais passam por *constant folding* em tempo de compilação.
- **Empacotamento Nativo (`trix package`, `v1.7.1`):**
  - Delega para `trix-desktop --package ...`, compilando `<arq.txr>` em `--target=web` (com rebase de `extern` relativo e Source Map v3) e copiando `index.html`, `dist/*.mjs(.map)` e assets estáticos para `resources/` (excluindo `.txr`, `.git/`, `target/`, `node_modules/` e `--out`).
  - `--target dir` gera uma pasta portável `<out>/<slug>/` com executável `<slug>`, `trix-app.json`, `resources/` e `trix-icon.png`.
  - `--target appimage` (Linux) monta `<out>/<slug>.AppDir/` (`AppRun` executável, `.desktop` com `Exec=`/`Icon=`/`StartupWMClass=`, ícone TX em `usr/share/icons/hicolor/256x256/apps/` + `.DirIcon`, `usr/bin/<slug>` e `usr/share/<slug>/`) e invoca `appimagetool` automaticamente se presente no `PATH`.
  - Modo standalone: ao abrir sem argumentos, `trix-desktop` detecta `trix-app.json` + `resources/` ao lado do executável ou em `../share/<slug>/`.
  - Pipeline CI `.github/workflows/package.yml` gera `.AppImage` (Linux), `.msi` (Windows) e `.dmg` (macOS) automaticamente em tags `v*`.
- **Casca Desktop Nativa (`trix-desktop` / `trix desktop`, `v1.5.0`):**
  - Compila automaticamente o `.txr` de entrada em `--target=web` para `<dir>/dist/<stem>.mjs` usando a biblioteca local `trix`.
  - Abre uma janela nativa configurável (`--title`, `--width`, `--height`; DevTools habilitado em builds debug) servindo os arquivos estáticos da pasta do projeto via **custom protocol `trix://localhost/...`** (zero portas TCP / sem servidor HTTP), com decodificação `%XX`, MIME types adequados e proteção contra path traversal (`403 Forbidden`).
  - Injeta a ponte IPC `window.trixDesktop` (`Object.freeze`):
    - `window.trixDesktop.setTitle(title)` — atualiza o título da janela nativa.
    - `window.trixDesktop.close()` — fecha a janela e encerra o processo.
    - `await window.trixDesktop.storageSave(key, value)` — salva UTF-8 no diretório local de dados (`$XDG_DATA_HOME/trix-desktop` ou `$HOME/.local/share/trix-desktop`) com sanitização estrita de chave (`[A-Za-z0-9_-]`, máx. 64 chars).
    - `await window.trixDesktop.storageLoad(key)` — lê o valor salvo ou retorna `null` se ausente.
- **Servidor LSP (`trix-lsp` / `trix lsp`):** comunica via JSON-RPC 2.0 sobre `stdio` oferecendo diagnósticos em memória (com overlays multi-arquivo, códigos `E0xx`, `hint:`, auto-detecção de `Target::Web` quando há `dom:*` sem `file:*`/`console:read*` e limpeza de diagnósticos obsoletos), `hover` (tipos, assinaturas, campos de `struct`, módulos/funções `extern` e ações dos 11 módulos da stdlib incluindo `dom:`), `go-to-definition` entre arquivos `.txr` (incluindo blocos e funções `extern`), `completion` (`:` para stdlib + aliases `extern` e `.` para campos de `struct`), `formatting` (delegado a `trix::formatter`) e mapeamento preciso UTF-8 ↔ UTF-16.
- **Extensão VS Code (`editors/vscode/`):** cliente LSP JSON-RPC 2.0 zero-dep com configuração opcional `trix.lspPath`, highlight de `extern`/`async`/`as` e fallback automático para `trix check --json` + `trix fmt --stdin` + autocomplete local embutido.

### Interoperabilidade Tipada JS/npm (`extern`, `v1.7.0`)

```trix
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
  fn notify(text: msg)
)
```

- **Sintaxe e escopo:** declaração de topo (`extern '<specifier>' as <alias> (...)`), compartilhável entre múltiplos arquivos `.txr` via `import`.
- **Tipagem e chamadas:** chamadas via `<alias>:<fn>(...)`; tipo de retorno opcional (`-> T`; omitido = `void`, rejeitado em expressão com `E031`). Interpolação rejeitada (`E031`); aridade ou função ausente gera `E037`.
- **Colisões e pureza:** alias não pode colidir com stdlib nem outro `extern` (`E030`), nem funções duplicadas no mesmo bloco (`E030`). Chamadas `extern` são sempre impuras (rejeitadas em `fn` pura e em `let` com `E034`).
- **Codegen ESM:** gera `import * as _ext_<alias> from '<specifier>';` após os imports `node:*`, reescrevendo caminhos relativos (`./`, `../`) do arquivo `.txr` de origem para o diretório do bundle `.mjs`. Funções `async fn` recebem `await` e checagem cooperativa de `AbortController`.

### Source Maps v3 em Rust Puro (`v1.7.0`)

- **Geração zero-dep (`src/codegen/sourcemap.rs`):** `trix build`, `trix run` e `trix dev` emitem automaticamente `<saida>.mjs.map` (Source Map v3 com `version: 3`, `file`, `sources`, `sourcesContent` e `mappings` Base64 VLQ) e anexam `//# sourceMappingURL=<nome>.mjs.map` ao `.mjs`.
- **Stack traces nativos:** `trix run` invoca `node --enable-source-maps` automaticamente, exibindo arquivos `.txr` e linhas originais em exceções de runtime.
- **Desativação opcional:** passe `--no-sourcemap` em `trix build`, `trix run` ou `trix dev` para suprimir `.mjs.map` e `//# sourceMappingURL=...`.

### Alvos de Compilação, Tree-Shaking e `trix dev` (`v1.3.0`)

- **Tree-shaking do runtime:** o codegen analisa quais módulos (`_console`, `_list`, `_map`, `_math`, `_text`, `_json`, `_convert`, `_file`, `_time`, `_http`, `_dom`) e imports `node:*` (`node:readline`, `node:process`, `node:fs/promises`) são realmente usados e omite todo o resto. Um programa mínimo gera zero helpers e zero imports `node:*`.
- **`--target=web` vs `--target=node` (`E039`):**
  - Em `--target=web`, módulos exclusivos de Node.js (`file:*` e `console:read*`) são rejeitados estaticamente com **`E039`** + `hint:`.
  - Em `--target=node`, o módulo nativo de browser/WebView **`dom:*`** é rejeitado estaticamente com **`E039`** + `hint:` orientando `--target=web` / `trix dev` / `trix desktop`.
  - Bundles `--target=web` emitem zero `node:*`, substituem `console:print` / `console:printLine` por `console.log(...)` e exportam automaticamente a API ESM: `export const load = { ... }`, `export const kill = { ... }` e `export { state, _fn_nome as nome }`.
- **`trix dev <arquivo.txr> [--port <n>]`:** compila automaticamente com `--target=web` para `<dir>/dist/<stem>.mjs`, serve arquivos estáticos com proteção contra path traversal (`403 Forbidden`), injeta `<script>new EventSource('/__trix_events').onmessage = () => location.reload();</script>` em páginas `.html`, monitora alterações em `.txr` (incluindo imports) e `.html`/`.css` e permanece online exibindo diagnósticos no terminal quando há erro de compilação.

---

## 9. Armadilhas Comuns (Guia Anti-Alucinação)

- **Não existe** `"aspas duplas"`, `{ chaves }`, `;` ou `//` / `/* */` — use `'...'`, `(...)`, `map(k = v)` e `<>`.
- **Não existem** tuplas, `null`/`undefined`, `any` nem `switch`/`match`.
- **Atribuição sem `attribute:`** (`x = 5`) é erro de parse — use `attribute:x = 5`.
- **Literal de `struct` ou `map` com `:`** (`User(name: 'Ana')`, `map('a': 1)`) é erro `E011` — use `=` (`User(name = 'Ana')`, `map('a' = 1)`).
- **Chave de `map<K, V>` não primitiva** (`list`/`struct`/`map`) gera `E031`; em **`json:stringify`/`json:parse`**, apenas `map<text, V>` é aceito (`K != text` gera `E031`).
- **`[]`, `map()` ou `json:parse(raw)` sem tipo esperado no contexto** gera erro semântico `E038`.
- **`vars(...)` local ou `let` dentro de `if`/`while`/`for`/`try`/`catch`** é erro (`let` também é proibido em `fn`).
- **Ler/escrever `vars` globais dentro de `fn`** é erro de pureza; `console:`, `file:`, `time:`, `http:`, `dom:` e módulos `extern` são proibidos em `fn` e `let` (`E034`).
- **Comparação encadeada** (`a < b < c`) é erro; `if x then ...` exige `x: bool` (sem *truthiness*).
- **`attribute:` em parâmetro, `for`, `catch` ou alvo de `let`** é erro semântico.
- **`import` dentro de bloco/`fn`** e **statements executáveis de topo em arquivo importado** são proibidos.
- **Mutadores de `list:` e `map:`** não aceitam destino imutável nem interpolação; em `fn`, apenas `vars(...)` local.
- **`+` não concatena `text` e não existe conversão implícita:** `'a' + 'b'` e `'x' + 1` são erro `E031` — use interpolação em `console:printLine('a' 'b')`, `text:join(['a', 'b'], '')` ou conversões explícitas `convert:toText` / `convert:toNum` / `convert:toBool`.
- **`file:*` / `console:read*` em `--target=web` e `dom:*` em `--target=node`:** geram erro semântico **`E039`** com `hint:` indicando o alvo compatível (`--target=node` vs `--target=web`).

---

## 10. Exemplo Completo Compacto

```trix
struct Item(
  text: name
  num: price
)

fn calcTotal(list<Item>: xs) -> num (
  vars(
    num: sum
  )
  for (it in xs) (
    if it.price < 0 then throw 'preço negativo'
    attribute:sum = sum + it.price
  )
  return sum
)

vars(
  list<Item>: cart
  num: total
)

main(
  let (calcTotal(cart) = total)
  attribute:cart = [Item(name = 'Livro', price = 40), Item(name = 'Café', price = 15)]
  list:removeAt(cart, 1)
  try (
    if total > 30 then
      console:printLine('alto=' total)
    else if total > 0 then
      console:printLine('baixo=' total)
    else
      console:printLine('vazio')
    end
  ) catch (err) (
    console:printLine('erro=' err)
  )
)

load:main()
```
