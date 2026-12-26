# Trix Language Specification (`v1.9.0`)

- **Extensão de arquivo:** `.txr`
- **Alvo de transpilação:** JavaScript (ESModules para Node.js / Bun / navegador)
- **Compilador:** Rust
- **Objetivos:** sintaxe legível e próxima da fala humana, reatividade nativa, controle explícito de ciclo de vida de blocos (`load:` / `kill:`), zero ambiguidade semântica para IAs e interoperabilidade direta com o ecossistema JS.

---

## 1. Estrutura de Blocos e Ciclo de Vida

O código Trix é organizado em **blocos nomeados** com parênteses `nome( ... )`. Não usa chaves `{}` nem ponto e vírgula `;`.

- **Declaração de variáveis:** bloco `vars( ... )`.
- **Blocos de lógica / camadas:** `main( ... )`, `menu( ... )`, `calc( ... )`, etc.
- **Comentários:** linha única começando com `<>`.

### Regras Semânticas de Ciclo de Vida (`v0.3`)
1. **Blocos independentes:** cada bloco possui seu próprio estado de execução (`active: bool`). Ativar um bloco não encerra nem altera outros blocos automaticamente. (Grupos/hierarquias de camadas ficam para versões futuras.)
2. **`load:nome(args)` é idempotente:** inicia/ativa o bloco apenas se ele não estiver ativo. A idempotência continua sendo verificada pelo nome do bloco: se `nome` já estiver em execução, novas chamadas `load:nome(...)` são ignoradas em vez de duplicar instâncias.
3. **`kill:nome()` tem efeito imediato e cancelamento real entre blocos (`AbortController`):**
   - O runtime mantém `_active = new Map()` mapeando `nome -> AbortController`.
   - Ao entrar em `_block_nome(...)`, é criado um `_ctrl = new AbortController()` registrado em `_active.set("nome", _ctrl)` e removido no `finally` apenas se `_active.get("nome") === _ctrl`.
   - `kill:alvo()` executa `_active.get("alvo")?.abort(); _active.delete("alvo");` (sem argumentos). Quando `alvo` é o bloco atual, também emite `return;` imediato.
   - Operações assíncronas do runtime (`_console.read*` / `readKey` e futuros módulos assíncronos) aceitam `{ signal }` opcional e encerram a espera quando `signal` é abortado.
   - Após cada `await` (inclusive `load:outro(...)`) e no início de cada iteração de loop (`while`/`for`), o código gerado verifica cooperativamente `if (_ctrl.signal.aborted) return;`, garantindo parada limpa e determinística mesmo em `kill:` cruzado.

```trix
<> Exemplo de controle de camadas
vars(
  text: name
)

main(
  attribute:name = console:read('Name: ')
  console:printLine('Hello, ' name)
  kill:main()
  console:printLine('Nunca será executado')
)

load:main()
```

### 1.1 Blocos com Parâmetros e Escopo Local (`v0.2`)

A partir da `v0.2`, blocos podem declarar parâmetros tipados e variáveis locais:

- **Sintaxe:** `nome(tipo: p1, tipo: p2)( ... )` na definição do bloco e `load:nome(arg1, arg2)` na chamada, com checagem estática de aridade e tipos.
  - Blocos sem parâmetros mantêm a forma retrocompatível `nome( ... )` e chamada `load:nome()`.
- **Escopo local:** `vars( ... )` pode ser declarado diretamente no corpo de um bloco (é proibido dentro de `if`/`else`/`while`/`for`). Não há hoisting: variáveis locais devem ser declaradas antes de serem referenciadas ou atribuídas no corpo do bloco.
- **Isolamento de `state.*`:** parâmetros e `vars(...)` locais compilam para variáveis locais JavaScript (`_local_<nome>`), reiniciadas a cada execução do bloco, sem poluir o estado global `state.*`.
- **Mutabilidade:** variáveis de `vars(...)` locais aceitam `attribute:`; parâmetros são somente-leitura (atribuir via `attribute:` gera erro semântico).
- **Sem shadowing:** nem parâmetros nem `vars(...)` locais podem colidir com `vars(...)` global, entre si, ou com variáveis de `for` no mesmo bloco.
- **Idempotência e recursão:** como `load:nome(args)` é idempotente pelo nome do bloco (`_active`), chamadas recursivas diretas ou indiretas para um bloco já ativo são silenciosamente ignoradas (recursão real fica para funções `fn` na `v0.3`).
- **Restrição de `let`:** `let` permanece exclusivo para variáveis globais (não pode apontar para nem referenciar parâmetros ou variáveis locais).
- **Sem `return` na `v0.2`:** blocos continuam sendo camadas/procedimentos sem valor de retorno (funções com `return` ficam para a `v0.3`).

```trix
saudar(text: nome, num: vezes)(
  vars(
    num: total
  )
  for (i in 0..vezes) (
    attribute:total = total + 1
    console:printLine('Olá, ' nome ' #' total)
  )
)

load:saudar('Trix', 3)
```

### 1.2 Funções Puras com Retorno: `fn` e `return` (`v0.3`)

Para reutilizar lógica com retorno tipado e recursão real sem interferir no ciclo de vida de blocos (`_active`), a Trix `v0.3` introduz funções **estritamente puras** (Opção A):

- **Sintaxe:**
  ```trix
  fn nome(tipo: p1, tipo: p2) -> tipoRetorno (
    <instrucoes>
    return <expr>
  )
  ```
  - Aceita 0 ou mais parâmetros tipados (ex.: `fn answer() -> num ( return 42 )`).
  - `return <expr>` só pode ser usado dentro de uma `fn`, com tipo estritamente compatível com `tipoRetorno`.
- **Pureza estrita:** dentro de uma `fn`:
  - **Permitido:** ler seus próprios parâmetros e `vars(...)` locais, mutar apenas suas próprias `vars(...)` locais com `attribute:`, usar `if`/`else`, `while`, `for`, `break`, `continue`, `return`, e chamar outras `fn` (incluindo **recursão direta e indireta**).
  - **Proibido (erro semântico):** ler ou escrever variáveis globais (`vars(...)` de topo), chamar `console:*` (ou qualquer módulo assíncrono), usar `load:`/`kill:` e declarar `let`.
- **Escopo e nomes:** parâmetros são somente-leitura e `vars(...)` locais não têm hoisting. Como funções puras **não** enxergam `state.*` (e compilam tudo para `_local_*`), a partir da `v1.0.1` parâmetros, `vars(...)` locais, variáveis de `for` e de `catch` dentro de `fn` **não colidem com `vars(...)` globais** — apenas colisões entre variáveis do próprio escopo local da `fn` são rejeitadas. Nomes de `fn` continuam sem poder colidir com nomes de blocos ou variáveis globais.
- **Retorno garantido (definite return):** todo caminho de execução de uma `fn` deve terminar com `return <expr>` (ex.: um `if` sem `else` que só retorna no ramo `then` não satisfaz o retorno).
- **Uso em expressões:** `nome(arg1, arg2)` pode ser usado em qualquer expressão tipada, incluindo `attribute:`, condições, `console:print*` e fórmulas reativas `let` (ex.: `let (add(v1, v2) = sum)`).
- **Compilação JS:** compila para função síncrona `function _fn_nome(_local_p1, ...) { ... }`, sem `_active` nem `async`/`await`.

```trix
fn add(num: a, num: b) -> num (
  return a + b
)

fn factorial(num: n) -> num (
  if n <= 1 then return 1
  return n * factorial(n - 1)
)

vars(
  num: v1, v2, sum
)

main(
  let (add(v1, v2) = sum)
  attribute:v1 = 10
  attribute:v2 = 5
  console:printLine('sum=' sum ', 5!=' (factorial(5)))
)

load:main()
```

### 1.3 Módulos e Múltiplos Arquivos (`import`) (`v0.7`)

A Trix `v0.7` permite dividir programas em múltiplos arquivos `.txr`, empacotando tudo em um **único bundle `.mjs`** na compilação:

- **Sintaxe (apenas nível superior):**
  ```trix
  import './math_utils.txr'
  import './models/user.txr'
  ```
  - O caminho deve ser uma string relativa ao arquivo que declara o `import`.
  - `import` é proibido dentro de blocos, `fn`, `if` ou loops.
- **Importação transitiva e deduplicação:**
  - Suporta cadeias transitivas (`main.txr` -> `a.txr` -> `common.txr`).
  - Grafos em diamante (`main.txr` -> `a.txr`, `b.txr` -> `common.txr`) deduplicam automaticamente usando o caminho canônico: cada arquivo é carregado e incluído no bundle **uma única vez**.
- **Detecção de ciclos entre arquivos:**
  - Dependências circulares (ex.: `a.txr -> b.txr -> a.txr`) geram erro de compilação explícito exibindo a cadeia do ciclo.
- **Símbolos compartilhados e colisões:**
  - Arquivos importados compartilham `struct`, `fn`, blocos nomeados e `vars(...)` globais no programa unificado.
  - Nomes duplicados ou colisões entre arquivos geram erro semântico indicando o arquivo correspondente.
- **Regra para instruções de topo:**
  - Instruções executáveis de topo (ex.: `load:main()`, `attribute:`, `console:printLine(...)`) são **proibidas em arquivos importados** (erro de compilação). Apenas o arquivo de entrada pode executar instruções de topo, garantindo importações sem efeitos colaterais.
- **Emissão JS (bundle único):**
  - O loader resolve os imports em ordem topológica (dependências antes do arquivo de entrada) e mescla as declarações em uma única AST, gerando um único arquivo `.mjs` autocontido (`dist/<stem>.mjs`).
- **Diagnósticos multi-arquivo:**
  - Erros léxicos, sintáticos e semânticos em arquivos importados exibem o caminho do arquivo `.txr` além de `linha:coluna` e trecho `^~~~`.

```trix
<> math_utils.txr
fn square(num: x) -> num (
  return x * x
)

<> main.txr
import './math_utils.txr'

main(
  console:printLine('5^2 = ' (square(5)))
)

load:main()
```

### 1.4 Interop JS/npm Tipada (`extern`) (`v1.7.0`)

Permite importar módulos ES JavaScript locais, APIs nativas do Node.js (`node:crypto`) ou pacotes npm com assinatura tipada e sintaxe `alias:acao(...)`, sem `{}` nem `;`:

```trix
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
)

main(
  attribute:n = helper:clamp(150, 0, 100)
  attribute:label = helper:fetchLabel('abc')
  console:printLine(label ': ' n)
)
```

- **Declaração (apenas nível superior):** `extern '<specifier>' as <alias> ( ... )`, proibida dentro de blocos, `fn`, `if` ou loops.
- **Especificadores aceitos:** caminhos relativos (`./helper.mjs`, `../lib.mjs`, reescritos em relação ao diretório do `.mjs` de saída quando compilado) e pacotes bare/Node (`dayjs`, `node:crypto`, emitidos literalmente).
- **Assinaturas:**
  - `fn nome(tipo: p1, ...) -> retorno` (síncrona) ou `async fn nome(tipo: p1, ...) -> retorno` (assíncrona).
  - O `-> retorno` é opcional; quando omitido, a função é `void` (permitida apenas como instrução).
- **Escopo e colisões:** blocos `extern` são compartilhados entre arquivos `.txr` via `import`. O `<alias>` não pode colidir com módulos da stdlib (`console`, `list`, `map`, `math`, `text`, `json`, `convert`, `file`, `time`, `http`, `dom`) nem com outro `extern` (`E030`). Funções duplicadas no mesmo bloco `extern` também geram `E030`.
- **Tipagem e pureza:**
  - Chamadas `alias:nome(...)` passam por checagem estática completa de aridade, tipos de parâmetros e tipo de retorno, e rejeitam `CallArg::Interpolated`.
  - Chamadas `extern` são tratadas como **impuras** (proibidas em `fn` pura e fórmulas `let` → **`E034`**).
- **Codegen JS:** emite `import * as _ext_<alias> from '<specifier>';` no topo do `.mjs`. Funções `async fn` emitem `await _ext_<alias>.<nome>(...)` e, em blocos, checagem cooperativa `if (_ctrl.signal.aborted) return;`.

## 2. Tipos e Verificação Estática (vars)

Todas as variáveis de estado são declaradas dentro de `vars( ... )`, agrupadas por tipo. `vars( ... )` pode ser declarado no nível superior (estado global `state.*`) ou diretamente no corpo de um bloco (escopo local, ver §1.1):

| Tipo | Equivalente JS | Valor padrão |
| --- | --- | --- |
| `num` | `number` | `0` |
| `text` | `string` | `""` |
| `char` | `string` (1 caractere) | `""` |
| `bool` | `boolean` | `false` |
| `list<T>` | `Array<T>` | `[]` |
| `map<K, V>` | `Map<K, V>` | `new Map()` |
| `Nome` (`struct`) | `Object` | `_default_Nome()` |

> A partir da `v1.2.0`, `list<T>` é recursivo (suportando `list<list<T>>`, `list<map<K, V>>`, `list<User>`, etc.) e `map<K, V>` aceita chaves primitivas (`text`, `num`, `char`, `bool`) e qualquer tipo válido em `V`.

```trix
vars(
  num: v1, v2, result
  text: name
  char: option
  bool: hasError
)
```

### Verificação Estática de Tipos
- A Trix aplica checagem estática em tempo de compilação, sem conversões implícitas silenciosas.
- Atribuir um valor de tipo incompatível (ex.: `attribute:age = 'Arthur'` quando `age` é `num`) gera erro de compilação.
- Uma variável só pode receber o resultado de um comando `console:read*` compatível com o seu tipo (`read` -> `text`, `readNum` -> `num`, `readChar`/`readKey` -> `char`, `readBool` -> `bool`).

### 2.1 Listas Tipadas (`list<T>`) (`v0.4`–`v1.2`)

- **Recursividade (`v1.2.0`):** `T` pode ser qualquer tipo válido — escalares, `struct`, `list<U>` (`list<list<T>>`) ou `map<K, V>` (`list<map<K, V>>`). Indexação e mutação suportam encadeamento arbitrário (`matrix[i][j]`, `attribute:matrix[i][j] = 1`).

- **Declaração e literais:**
  ```trix
  vars(
    list<num>: scores
    list<text>: names
  )

  main(
    attribute:scores = [10, 20, 30]
    attribute:names = ['Ana', 'Beto']
  )
  ```
  - Literais `[a, b, c]` são homogêneos e tipados estaticamente; misturar tipos (ex.: `[1, 'a']`) gera erro semântico.
  - O literal vazio `[]` infere seu tipo `list<T>` a partir do contexto esperado (`attribute:`, `return`, argumento de `fn`/`load:`). Fora de contexto tipado, gera erro semântico.
- **Indexação:**
  - **Leitura:** `scores[i]` exige `i: num` e retorna `T`.
  - **Escrita:** `attribute:scores[i] = valor` exige `i: num` e `valor: T`. É proibida em parâmetros, variáveis de `for` e alvos de `let`.
- **Módulo nativo síncrono `list:`** (diferente de `console:`, **não** usa `await`):
  | Comando Trix | Tipo de retorno | Natureza | Comportamento |
  | --- | --- | --- | --- |
  | `list:len(xs)` | `num` | Puro | Retorna a quantidade de elementos |
  | `list:push(xs, valor)` | — | Mutador | Adiciona `valor: T` ao final de `xs` |
  | `list:pop(xs)` | `T` | Mutador | Remove e retorna o último elemento (`RangeError` se vazia) |
  | `list:removeAt(xs, idx)` | `T` | Mutador | Remove e retorna o elemento em `idx: num` (`RangeError` se inválido; aceito como instrução ou expressão) |
  | `list:clear(xs)` | — | Mutador | Esvazia `xs` in-place |
  | `list:slice(xs, inicio, fim)` | `list<T>` | Puro | Retorna nova lista com cópia de `[inicio, fim)` |
  | `list:concat(a, b)` | `list<T>` | Puro | Retorna nova lista unindo `a` e `b` (mesmo `T`) |
- **Erros em runtime:** acesso/escrita/remoção fora dos limites (`i < 0 || i >= xs.length || !Number.isInteger(i)`) ou `list:pop` em lista vazia lança `RangeError` explícito via helpers `_list.get`, `_list.set`, `_list.removeAt` e `_list.pop` (em vez de propagar `undefined` silenciosamente).
- **Iteração no `for`:**
  ```trix
  for (s in scores) (
    console:printLine('Score: ' s)
  )
  ```
  - Convive com `for (i in 0..10)`. `s` tem tipo `T` inferido de `list<T>`, escopo local, somente-leitura e sem shadowing.
- **Uso com `fn` e `let`:**
  - `fn` pode receber `list<T>` (parâmetro somente-leitura) e retornar `list<T>` ou escalar.
  - Operações puras (`list:len`, `xs[i]`, `list:slice`, `list:concat`) são permitidas dentro de `fn` e de fórmulas `let`.
  - Operações mutadoras (`list:push`, `list:pop`, `list:removeAt`, `list:clear` e `attribute:xs[i] = ...`) aceitam qualquer variável mutável **ou caminho mutável de `struct`/lista** (ex.: `list:push(user.profile.tags, 'x')`). Continuam proibidas em parâmetros, variáveis de `for`, alvos de `let` e variáveis globais dentro de `fn`.
  - Fórmulas `let` rastreiam as listas referenciadas (ex.: `let (list:len(scores) = total)`, `let (sumList(scores) = total)`) no grafo de dependências para detecção de ciclos.

### 2.2 Registros Tipados (`struct`) (`v0.5`)

- **Declaração (nível superior):**
  ```trix
  struct User(
    text: name
    num: age
    bool: active
  )
  ```
  - Campos podem ser escalares (`num`, `text`, `char`, `bool`), listas 1D (`list<T>`) ou outra `struct` declarada.
  - Definições cíclicas/recursivas de `struct` (ex.: `struct Node( Node: next )`) são proibidas em tempo de compilação (garante construção finita de valores padrão).
  - Nomes de `struct` não podem colidir com `vars` globais, blocos ou funções `fn`.
- **Construção (literal nomeado e construtor padrão):**
  - Literal com todos os campos obrigatórios usando `=`: `User(name = 'Ana', age = 25, active = true)` (ordem livre, sem duplicatas e sem campos desconhecidos; usa `=` em vez de `:` para evitar ambiguidade com chamadas `modulo:acao(...)`).
  - Construtor padrão sem argumentos: `User()` cria uma instância nova com todos os campos em seus valores padrão.
- **Acesso e atribuição de campos:**
  - **Leitura:** `user.name`, encadeável com listas e chamadas (`users[0].name`, `makeUser().age`).
  - **Escrita:** `attribute:user.age = 18` e `attribute:users[0].age = 18` (proibida em parâmetros, variáveis de `for` e alvos de `let`).
- **Semântica em JS (referência) e valores padrão:**
  - Compila para objetos JS simples (`{ name: "Ana", age: 25, active: true }`), seguindo **semântica por referência** em atribuições e passagens (consistente com `list<T>` e interoperável com JS).
  - Cada `struct` gera uma função fábrica `_default_Nome()` usada na inicialização de `vars( Nome: u )` e em `Nome()`, garantindo instâncias novas de listas/structs internas a cada criação (sem compartilhar o mesmo array entre instâncias).
- **Uso com `list<Nome>`, `fn` e `let`:**
  - `list<User>`: suporta literais `[User(...)]`, `list:push`/`pop`/`len`/`slice`/`concat`/`clear` e `for (u in users) ( console:printLine(u.name) )`.
  - `fn` (pureza estrita): pode receber `User` ou `list<User>` como parâmetros **somente-leitura** (proibido `attribute:u.age = ...` em parâmetros), construir `User(...)`, mutar apenas `vars( User: local )` locais da própria `fn` e retornar `User` ou escalar.
  - `let`: pode ler `user.age`, `users[0].name` ou chamar `fn` puras sobre structs/listas; o grafo de dependências rastreia os identificadores base para detecção de ciclos.

### 2.3 Mapas Tipados (`map<K, V>`) (`v1.2.0`)

Mapas associativos tipados, sem `{}` nem `;`, representados em runtime por `Map` nativo do JavaScript (valor padrão `new Map()`, preservando os tipos reais de chaves `num`/`bool` sem coerção para string):

- **Restrição de chave e valor:**
  - `K` deve ser estritamente primitivo (`text`, `num`, `char` ou `bool`), evitando armadilhas de identidade por referência. Chaves não primitivas (`list`, `struct`, `map`) geram erro semântico `E031` com `hint:`.
  - `V` aceita qualquer tipo válido (escalar, `struct`, `list<T>` ou outro `map<K2, V2>`).
- **Literais sem `{}`:**
  - `map()` cria um mapa vazio e exige tipo esperado no contexto (`attribute:`, `return`, argumento de `fn`/`load:`, valor de `struct`/lista/mapa), assim como `[]`. Fora de contexto tipado, gera erro semântico `E038`.
  - `map(k1 = v1, k2 = v2)` segue a mesma sintaxe `=` dos literais de `struct`; as chaves podem ser expressões arbitrárias de tipo `K` (ex.: `map('a' = 1, 'b' = 2)`, `map(1 = true, 2 = false)`), e todas as chaves/valores devem ser homogêneos.
- **Indexação e mutação:**
  - **Leitura:** `m[k]` exige `k: K` e retorna `V`. Se a chave não existir, lança `RangeError` explícito via helper `_map.get(m, k)` (preservando ausência de `null`/`undefined`).
  - **Escrita:** `attribute:m[k] = v` insere ou atualiza a chave em caminho mutável, suportando encadeamento completo (`attribute:byId[id].paid = true`, `attribute:matrix[i][j] = 1`). Proibida em parâmetros, variáveis de `for`, `catch` e alvos de `let`.
- **Módulo nativo síncrono `map:`** (rejeita argumentos interpolados; `map` também é aceito como módulo quando seguido de `:`):
  | Comando Trix | Tipo de retorno | Natureza | Comportamento |
  | --- | --- | --- | --- |
  | `map:len(m)` | `num` | Puro | Retorna a quantidade de pares (`m.size`) |
  | `map:has(m, k)` | `bool` | Puro | Indica se a chave `k: K` existe em `m` |
  | `map:getOr(m, k, fallback)` | `V` | Puro | Retorna o valor de `k` ou `fallback: V` se ausente (sem lançar erro) |
  | `map:keys(m)` | `list<K>` | Puro | Retorna nova lista com as chaves (`Array.from(m.keys())`) |
  | `map:values(m)` | `list<V>` | Puro | Retorna nova lista com os valores (`Array.from(m.values())`) |
  | `map:set(m, k, v)` | — | Mutador | Insere ou atualiza `k -> v` em `m` (exige caminho mutável) |
  | `map:remove(m, k)` | `bool` | Mutador | Remove `k` e retorna `true` se existia (`m.delete(k)`) |
  | `map:clear(m)` | — | Mutador | Remove todas as entradas in-place (`m.clear()`) |
- **Uso com `fn` e `let`:**
  - Ações puras (`map:len`, `map:has`, `map:getOr`, `map:keys`, `map:values`, `m[k]`) são permitidas em blocos, `fn` pura e fórmulas `let`.
  - Mutadores (`map:set`, `map:remove`, `map:clear` e `attribute:m[k] = v`) exigem caminho mutável, são proibidos em `let` e, dentro de `fn` pura, aceitam apenas `vars(...)` local.
  - O grafo de dependências de `let` rastreia identificadores base referenciados em `m[k]` e `map:*` para detecção de ciclos.

```trix
vars(
  map<text, num>: scores
  list<list<num>>: matrix
)

main(
  attribute:scores = map('ana' = 10, 'beto' = 8)
  attribute:scores['caio'] = 9
  attribute:matrix = [[1, 2], [3, 4]]
  attribute:matrix[1][0] = 99
  console:printLine('ana=' (scores['ana']) ', dave=' (map:getOr(scores, 'dave', 0)))
)
```

## 3. Atribuição Reativa (attribute:) e Fórmulas Lazy (let)

A Trix possui reatividade nativa (semelhante a planilhas ou signals):

### 3.1 attribute:alvo = valor
Atribuição forçada e imediata (conceito similar a `!important`). Sobrescreve o valor atual da variável e dispara a atualização de qualquer fórmula `let` que dependa dela. Não pode atribuir a uma variável que seja destino de uma fórmula `let` (alvos de `let` são somente-leitura).

```trix
attribute:v1 = 10
attribute:v2 = console:readNum('Value 2: ')
```

### 3.2 let (expressao = destino)
Declara uma fórmula lazy e reativa da esquerda para a direita.
- Não é calculada no momento da declaração.
- É avaliada automaticamente sempre que `destino` for lido.
- **Alvo único e somente-leitura:** cada variável pode ser destino de no máximo uma fórmula `let` em todo o programa e não pode ser reatribuída via `attribute:`.
- **Escopo de declaração:** fórmulas `let` não podem ser declaradas dentro de blocos `if`/`else`, loops (`while`/`for`) ou `try`/`catch`; devem ser declaradas no topo ou diretamente no corpo de um bloco.
- **Dependências em cadeia:** uma fórmula `let` pode depender de variáveis simples ou de outras fórmulas `let`.
- **Detecção de ciclos:** dependências circulares (ex.: `let (b + 1 = a)` e `let (a + 1 = b)`) devem gerar erro semântico em tempo de compilação, evitando recursão infinita em runtime.
- **Divisão e resto por zero (`/` e `%`):** seguem a semântica IEEE 754 do JavaScript (`Infinity`, `-Infinity` ou `NaN`, com `%` preservando o sinal do dividendo), a menos que sejam validados explicitamente no código.

```trix
let (v1 / v2 = result)
let (result * 2 = doubled)
```

Mapeamento JS recomendado: getters dentro de um objeto de estado (`get result() { return state.v1 / state.v2; }`).

## 4. Fluxo, Operadores e Encadeamento

### 4.1 Encadeamento com | (Pipe)
O operador `|` encadeia ações sequenciais na mesma linha ou dentro de um bloco `then`/`else`.

```trix
load:calc() | kill:menu()
```

### 4.2 Condicionais e Comparação Distribuída
A Trix aceita tanto a forma explícita quanto a comparação distribuída (mais próxima da linguagem natural).

**Regra de precedência (v0.1):** a comparação distribuída é suportada exclusivamente no formato simples `A (or|and) B <op> X`, onde o mesmo operador `<op>` e valor `X` se aplicam a ambos os lados. Para expressões mais complexas ou com operadores diferentes, deve-se usar a forma explícita.

```trix
<> Comparação distribuída: (v1 == 0 || v2 == 0)
if v1 or v2 == 0 then
  attribute:hasError = true | console:printLine('Error: values cannot be 0.')
else
  console:printLine('Result: ' result)
end

<> Forma explícita (obrigatória para condições mistas)
if v1 == 0 or v2 < 0 then
  kill:main()
end

<> Encadeamento else if (v1.0.1) — único `end` compartilhado
if option == 1 then
  load:listTasks()
else if option == 2 then
  load:addTask()
else
  console:printLine('Opção inválida.')
end
```

A partir da `v1.0.1`, `else if <condicao> then` é desaçucarado para um `Stmt::If` aninhado no `else_body` da AST, compartilhando um único `end` de fechamento. A forma multilinha `else` seguido de quebra de linha + `if` continua retrocompatível exigindo seu próprio `end`.

### 4.3 Operadores e Precedência (`v0.2`)

A tabela abaixo define a precedência dos operadores da **menor** para a **maior**:

| Nível | Operadores | Associatividade | Tipos (entrada → saída) |
| --- | --- | --- | --- |
| 1 | `or` | Esquerda | `(bool, bool) → bool` |
| 2 | `and` | Esquerda | `(bool, bool) → bool` |
| 3 | `not` (unário) | Direita | `bool → bool` |
| 4 | `==`, `!=`, `<`, `<=`, `>`, `>=` | Sem encadeamento | `==`/`!=`: `(T, T) → bool`; ordem: `(num, num) → bool` |
| 5 | `+`, `-` | Esquerda | `(num, num) → num` |
| 6 | `*`, `/`, `%` | Esquerda | `(num, num) → num` |
| 7 | `-` (unário) | Direita | `num → num` |
| 8 | Literais, identificadores, `modulo:acao(...)`, `(expr)` | — | Conforme símbolo/expressão |

Regras estritas para os novos operadores da `v0.2`:

- **`not` (negação lógica unária):**
  - Exige operando do tipo `bool` e retorna `bool`. Qualquer outro tipo (ex.: `not 0`, `not 'a'`) gera erro semântico em tempo de compilação.
  - Por ser associativo à direita e ficar **acima** de `and`/`or` e **abaixo** das comparações, `not not x` é válido e `not a == 0` é interpretado como `not (a == 0)`.
  - Compila para `(!expr)` em JavaScript.
- **`%` (resto / módulo):**
  - Exige ambos os operandos do tipo `num` e retorna `num`. Qualquer outro tipo gera erro semântico em tempo de compilação.
  - Possui a mesma precedência de `*` e `/` e segue a semântica IEEE 754 do JavaScript (ex.: `10 % 3 == 1`, `-7 % 2 == -1`, `10 % 0` resulta em `NaN`).
  - Compila para `(a % b)` em JavaScript.

```trix
if not hasError and v1 % 2 == 0 then
  console:printLine('Even: ' v1)
end
```

### 4.4 Loops: `while`, `for`, `break` e `continue` (`v0.2`)

Seguindo o estilo da linguagem, os loops usam parênteses `(...)` no lugar de chaves `{}`:

#### `while`
```trix
while (<condicao>) (
  <instrucoes>
)
```
- `<condicao>` deve ser estritamente do tipo `bool` (aceita também comparação distribuída, ex.: `while (a or b != 0) ( ... )`). Qualquer outro tipo gera erro semântico em tempo de compilação.
- Compila para `while (<condicao>) { ... }` em JavaScript.

#### `for` (intervalo numérico e lista)
```trix
for (<var> in <inicio>..<fim>) (
  <instrucoes>
)

for (<item> in <lista>) (
  <instrucoes>
)
```
- Itera sobre o intervalo numérico semiaberto `[inicio, fim)` (de `inicio` até `fim - 1`, passo `+1`). Se `inicio >= fim`, o corpo executa `0` vezes.
- `<inicio>` e `<fim>` devem ser expressões do tipo `num` e são avaliados **uma única vez** antes do início do loop.
- **Escopo e regras de `<var>`:**
  - Declarada implicitamente com tipo `num` e **escopo local exclusivo** ao corpo do `for` (não deve constar em `vars(...)`).
  - **Sem shadowing / colisão:** `<var>` não pode ter o mesmo nome de uma variável global de `vars(...)` nem de um `for` externo envolvente (erro semântico).
  - **Somente-leitura:** `attribute:<var> = ...` dentro do loop gera erro semântico.
  - `<inicio>` e `<fim>` são avaliados fora do escopo de `<var>` (ex.: `for (i in i..10)` é rejeitado).
- Compila para variável local isolada (`_local_<var>`) e limite pré-calculado (`const _end_N = ...; for (let _local_<var> = ...; _local_<var> < _end_N; _local_<var>++) { ... }`).

#### `break`, `continue` e restrição de `let`
- **`break`:** encerra imediatamente o loop (`while` ou `for`) mais interno.
- **`continue`:** pula para a próxima iteração do loop mais interno.
- **Validação semântica:** `break` e `continue` fora de qualquer loop geram erro semântico em tempo de compilação. Podem ser usados em `if` inline e em pipes `|` dentro de loops.
- **Proibição de `let`:** assim como em `if`/`else`, declarações `let (... = destino)` são proibidas dentro de `while` e `for`.

```trix
for (i in 0..5) (
  if i % 2 == 0 then continue
  console:printLine('Ímpar: ' i)
)
```

### 4.5 Tratamento de Erros: `try`, `catch` e `throw` (`v0.8`)

Permite capturar erros de runtime (`RangeError` de `list:`, `TypeError`/`SyntaxError` de `json:parse`, falhas de `file:` em blocos) e lançar erros customizados de forma segura e tipada:

```trix
try (
  <instrucoes>
) catch (err) (
  <instrucoes>
)

throw 'mensagem de erro'
```

- **Sintaxe e tipagem:**
  - `throw <expr>` exige `<expr>` do tipo `text` e compila para `throw new Error(<expr>);`.
  - No `catch (err)`, a variável `err` tem tipo `text`, escopo local exclusivo ao corpo do `catch`, é **somente-leitura** (`attribute:err = ...` é proibido) e **não permite shadowing** (não pode colidir com `vars` globais, parâmetros, `vars` locais, `for` ou `catch` envolvente).
  - Em JavaScript, a captura extrai a mensagem via `raw instanceof Error ? raw.message : String(raw)`.
- **Escopo e pureza:**
  - `try`/`catch` e `throw` são permitidos tanto em blocos quanto em funções puras `fn`.
  - Assim como em `if`/`while`/`for`, é proibido declarar `let` ou `vars(...)` local dentro de `try` ou `catch`.
- **Retorno garantido em `fn` (`stmts_always_return`):**
  - `throw <expr>` encerra incondicionalmente o caminho de execução (conta como caminho encerrado para retorno garantido).
  - Um `try`/`catch` garante retorno se e somente se **ambos** os ramos (`try` e `catch`) garantirem `return` ou `throw`.
- **Interação com `AbortController` em blocos:**
  - Dentro de blocos, a primeira instrução emitida no `catch` é `if (_ctrl.signal.aborted) return;`, garantindo que cancelamentos cooperativos disparados por `kill:` nunca sejam tratados como erro comum.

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
```

## 5. Strings e Interpolação sem +

Strings usam aspas simples `'...'`. Para evitar ambiguidade no lexer/parser:
- Identificadores simples (`v1`, `result`) ficam fora das aspas, separados por espaço.
- Expressões com operadores devem ficar entre parênteses (`(v1 + v2)`).
- O transpilador une tudo automaticamente em uma template string JS.

```trix
console:print('Result of ' v1 ' / ' v2 ' = ' result)
console:printLine('Double: ' (v1 * 2))
```

Compila para:

```javascript
_console.print(`Result of ${state.v1} / ${state.v2} = ${state.result}`);
_console.printLine(`Double: ${state.v1 * 2}`);
```

## 6. Runtime Padrão: Módulo console:

Chamadas de I/O seguem o padrão `modulo:acao`. O transpilador injeta um runtime JS com as seguintes funções assíncronas para terminal (Node.js / Bun):

| Comando Trix | Tipo de retorno | Comportamento | Em caso de entrada inválida |
| --- | --- | --- | --- |
| `console:print(...)` | — | Escreve no terminal sem quebra de linha | — |
| `console:printLine(...)` | — | Escreve no terminal com quebra de linha | — |
| `console:read(prompt?)` | `text` | Lê uma linha como `text` (com `trim()`) | Retorna `""` se vazio |
| `console:readNum(prompt?)` | `num` | Lê e converte para `num` (aceita `,` ou `.`) | Exibe erro e repete o prompt |
| `console:readChar(prompt?)` | `char` | Lê uma linha e retorna o primeiro caractere | Retorna `""` se vazio |
| `console:readBool(prompt?)` | `bool` | Lê `y/yes/s/sim/true/1` ou `n/no/nao/não/false/0` | Exibe erro e repete o prompt |
| `console:readKey(prompt?)` | `char` | Captura uma única tecla imediatamente, sem Enter | Sem TTY, ignora `setRawMode` e lê o próximo byte |

Implementação de `console:readKey` no Runtime JS:

```javascript
import { stdin, stdout } from "node:process";

async function readKey(prompt = "", signal = null) {
  if (signal?.aborted) return "";
  if (!stdin.isTTY) {
    const line = await _question(prompt, signal);
    return line[0] ?? "";
  }
  if (prompt) stdout.write(prompt);
  _rl.pause();
  return new Promise((resolve) => {
    const wasRaw = Boolean(stdin.isRaw);
    stdin.setRawMode(true);
    stdin.resume();

    const cleanup = () => {
      stdin.off("data", onData);
      if (signal) signal.removeEventListener("abort", onAbort);
      stdin.setRawMode(wasRaw);
      _rl.resume();
    };
    const onAbort = () => {
      cleanup();
      resolve("");
    };
    const onData = (buf) => {
      cleanup();
      const key = buf.toString("utf8");
      if (key === "\u0003") {
        // Ctrl+C encerra o processo normalmente
        process.exit(0);
      }
      resolve(key);
    };

    if (signal) {
      signal.addEventListener("abort", onAbort, { once: true });
    }
    stdin.on("data", onData);
  });
}
```

### 6.1 Biblioteca Padrão (Stdlib): `math:`, `text:`, `json:`, `convert:`, `file:`, `time:` e `http:` (`v0.6`–`v1.1`)

Os módulos da Stdlib seguem a convenção `modulo:acao(...)`. Os módulos **`math:`**, **`text:`**, **`json:`** e **`convert:`** são **síncronos e puros** (sem `await`, permitidos em blocos, `fn` e `let`). Os módulos **`file:`**, **`time:`** e **`http:`** são **impuros** (proibidos em `fn` e `let`); com exceção de `time:now()` (síncrono), todos os demais usam `await` e `AbortController` (`_ctrl.signal`) em blocos.

#### `math:` (síncrono e puro)
| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `math:abs(x)` | `num -> num` | Valor absoluto |
| `math:floor(x)` | `num -> num` | Arredonda para baixo |
| `math:ceil(x)` | `num -> num` | Arredonda para cima |
| `math:round(x)` | `num -> num` | Arredonda para o inteiro mais próximo |
| `math:sqrt(x)` | `num -> num` | Raiz quadrada |
| `math:min(a, b)` | `(num, num) -> num` | Menor valor |
| `math:max(a, b)` | `(num, num) -> num` | Maior valor |
| `math:pow(base, exp)` | `(num, num) -> num` | Potência (`base ** exp`) |

#### `text:` (síncrono e puro)
> `text` permanece palavra reservada (`TokenKind::Text`), mas o parser também aceita `text:` como nome de módulo (mesmo tratamento de `list:`).

| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `text:len(s)` | `text -> num` | Número de caracteres (`.length`) |
| `text:upper(s)` | `text -> text` | Converte para maiúsculas |
| `text:lower(s)` | `text -> text` | Converte para minúsculas |
| `text:trim(s)` | `text -> text` | Remove espaços nas extremidades |
| `text:contains(s, sub)` | `(text, text) -> bool` | Indica se `sub` ocorre em `s` |
| `text:replace(s, from, to)` | `(text, text, text) -> text` | Substitui todas as ocorrências (`replaceAll`) |
| `text:split(s, sep)` | `(text, text) -> list<text>` | Divide `s` usando `sep` |
| `text:join(parts, sep)` | `(list<text>, text) -> text` | Une os elementos de `parts` com `sep` |

#### `json:` (síncrono e puro — 100% tipado, sem `any`)
| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `json:stringify(val)` | `T -> text` | Serializa escalar, `list<T>` (incl. aninhadas), `struct` ou `map<text, V>` para JSON |
| `json:parse(raw)` | `text -> T` | Desserializa JSON com tipo esperado `T` no contexto e validação de schema em runtime |

- **Tipagem estática de `json:parse(raw)`:**
  - Exige um tipo esperado `T` no contexto (`attribute:`, `return`, `let`, argumento de `fn`/`load:`). Fora de contexto tipado, gera erro semântico em tempo de compilação (não existe tipo `any` solto).
  - O compilador gera `_json.parse(raw, <schema>)` usando a estrutura estática de `T` (escalares, `list<T>` recursiva, `map<text, V>` e campos de `struct`). Em runtime, valida o resultado de `JSON.parse(raw)` contra `<schema>` e lança `TypeError` se não corresponder a `T` (ou `SyntaxError` se o JSON for inválido).
  - Para `struct`, `json:parse` valida todos os campos obrigatórios e ignora campos extras presentes no JSON.
  - **Mapas em `json:` (`v1.2.0`):** `json:stringify` converte `Map` (`map<text, V>`) para objeto JSON `{}` e `json:parse` converte objeto JSON `{}` de volta para `Map` validando recursivamente cada valor `V`. Tentar usar `json:stringify` ou `json:parse` com `map<K, V>` onde `K != text` gera erro semântico `E031` com `hint:` explicando que chaves JSON devem ser `text`.

#### `convert:` (síncrono e puro — permitido em blocos, `fn` e `let`) (`v1.1.0`)
Conversões explícitas e seguras entre tipos primitivos (sem conversões implícitas silenciosas). Argumentos interpolados são rejeitados em tempo de compilação.

| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `convert:toText(val)` | `(num \| bool \| char \| text) -> text` | Converte para `text` via `String(val)` |
| `convert:toNum(val)` | `(text \| bool) -> num` | `bool`: `true -> 1`, `false -> 0`. `text`: aplica `trim()`, aceita `.` ou `,` como separador decimal e lança `Error` se vazio ou `NaN` (capturável via `try`/`catch`) |
| `convert:toBool(val)` | `(num \| text) -> bool` | `num`: `0` ou `NaN -> false`, demais `-> true`. `text`: `trim()` case-insensitive aceitando `true`/`1`/`s`/`sim`/`y`/`yes` e `false`/`0`/`n`/`nao`/`não`/`no`; lança `Error` em valor inválido (capturável via `try`/`catch`) |

#### `file:` (assíncrono e impuro — proibido em `fn` e `let`)
Usa `node:fs/promises` com `await`, propagação de `_ctrl.signal` (`AbortController`) e checagem cooperativa `if (_ctrl.signal.aborted) return;` em blocos:

| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `file:read(path)` | `text -> text` | Lê arquivo UTF-8 |
| `file:write(path, content)` | `(text, text) -> void` | Escreve/sobrescreve arquivo UTF-8 (proibido em expressão) |
| `file:append(path, content)` | `(text, text) -> void` | Acrescenta conteúdo ao final em UTF-8 (proibido em expressão) |
| `file:exists(path)` | `text -> bool` | Verifica se o caminho existe (`fs.access`) |

#### `time:` (impuro — proibido em `fn` e `let`)
| Comando Trix | Assinatura | Natureza | Comportamento |
| --- | --- | --- | --- |
| `time:now()` | `() -> num` | Síncrono / Impuro | Timestamp atual em ms (`Date.now()`; proibido em `fn`/`let` por ser não-determinístico) |
| `time:sleep(ms)` | `num -> void` | Assíncrono / Impuro | Aguarda `ms` milissegundos (proibido em expressão); cancela com `clearTimeout` no evento `abort` para não prender o event loop ao dar `kill:` |

#### `http:` (assíncrono e impuro — proibido em `fn` e `let`)
Usa `fetch` nativo do Node.js / Bun com `{ signal: _ctrl.signal }` e checagem cooperativa `if (_ctrl.signal.aborted) return;` em blocos:

| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `http:get(url)` | `text -> text` | Requisição `GET` retornando corpo como `text` |
| `http:post(url, body)` | `(text, text) -> text` | Requisição `POST` (`text/plain; charset=utf-8`) retornando corpo como `text` |
| `http:postJson(url, body)` | `(text, text) -> text` | Requisição `POST` (`application/json`) retornando corpo como `text` (combina com `json:stringify`/`json:parse`) |

- **Erros HTTP:** respostas com `!res.ok` (status 4xx/5xx) lançam `Error` contendo status e mensagem (ex.: `HTTP 404 Not Found`), capturável via `try`/`catch`.
- **Cancelamento (`kill:`):** se `signal?.aborted`, a operação retorna `""` limpo (sem lançar erro) e o bloco encerra via `if (_ctrl.signal.aborted) return;`.

```trix
struct ApiReply(
  bool: ok
  text: echo
)

main(
  vars(
    num: t0
    text: raw
    ApiReply: reply
  )
  attribute:t0 = time:now()
  time:sleep(10)
  try (
    attribute:raw = http:postJson('http://127.0.0.1:8080/echo', '{"hello":"trix"}')
    attribute:reply = json:parse(raw)
    console:printLine('ok=' reply.ok ', echo=' reply.echo ', elapsed=' (time:now() - t0))
  ) catch (err) (
    console:printLine('HTTP error: ' err)
  )
)
```

```trix
struct Config(
  text: name
  num: version
)

fn normalizeName(text: raw) -> text (
  return text:upper(text:trim(raw))
)

main(
  vars(
    Config: cfg, loaded
    text: raw
  )
  attribute:cfg = Config(name = normalizeName('  trix  '), version = math:pow(2, 2))
  attribute:raw = json:stringify(cfg)
  file:write('/tmp/trix_cfg.json', raw)
  if file:exists('/tmp/trix_cfg.json') then
    attribute:loaded = json:parse(file:read('/tmp/trix_cfg.json'))
    console:printLine(loaded.name ' v' loaded.version)
  end
)

load:main()
```

### 6.2 Tree-shaking do Runtime & Alvo Web (`--target=web`) (`v1.3.0`)

- **Tree-shaking modular do `RUNTIME_JS`:** o compilador analisa o uso real de módulos/helpers na AST (`_console`, `_list`, `_map`, `_math`, `_text`, `_json`, `_convert`, `_file`, `_time`, `_http`, `_dom`) e emite no `.mjs` **apenas** os helpers necessários:
  - `node:fs/promises` só é importado quando `file:` é usado.
  - `node:readline` (`_rl` / `_question`) só é importado/inicializado quando há uso real de `console:read*` (evitando abrir `stdin` em scripts que só usam `file:` ou `console:print*`).
  - `node:process` (`stdin` / `stdout`) só é importado quando `console:readKey` (ou `console:read*`) é usado.
  - `_console.close()` só é emitido em `_entry()` quando `target == node` e há uso de `console:read*`.
- **Alvo `--target=web` (padrão `--target=node`):**
  - Gera um ESModule `.mjs` 100% compatível com navegador (**zero imports `node:*`**).
  - `console:print` / `console:printLine` usam `console.log`; `http:` usa `fetch` nativo; `time:` usa `Date.now` / `setTimeout`; `list:`, `map:`, `math:`, `text:`, `json:` e `convert:` funcionam normalmente.
  - Usar `file:*` ou `console:read*` com `--target=web` gera erro semântico estruturado **`E039`** com `hint:` claro informando que o módulo/ação requer `--target=node`.
  - **Exports nativos do bundle web:**
    - `export const load = { <bloco>: (...args) => _block_<bloco>(...args), ... };`
    - `export const kill = { <bloco>: () => { _active.get("<bloco>")?.abort(); _active.delete("<bloco>"); }, ... };`
    - `export { state, _fn_<nome> as <nome>, ... };`
    Permite que um `index.html` importe o `.mjs` diretamente via `<script type="module">` sem precisar de `server.mjs`.

### 6.3 Módulo Nativo `dom:` (Exclusivo `--target=web` / `trix-desktop`) (`v1.6.0`)

Permite manipular HTML, CSS, atributos, eventos e modais diretamente em `.txr` usando o ciclo de vida nativo (`load:` / `kill:`) sem callbacks:

- **Pureza e alvo:** `dom:` é **impuro** (proibido em `fn` pura e fórmulas `let` → **`E034`**) e **exclusivo de `--target=web`** (usar `dom:*` em `--target=node` gera erro estruturado **`E039`** com `hint:` sugerindo `--target=web`).
- **Tree-shaking:** `_dom` só é emitido no `.mjs` quando `dom:` é efetivamente usado na AST.
- **Interpolação de strings:** `setHtml`, `setText`, `appendHtml`, `appendCss` e `setCss` aceitam argumentos interpolados (`CallArg::Interpolated`) no conteúdo HTML/CSS/texto (além de expressões `text` simples).

#### Ações síncronas (sem `await`)
| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `dom:setHtml(selector, html)` | `(text, text) -> void` | Define `innerHTML` do primeiro elemento que casa com `selector` (proibido em expressão) |
| `dom:setText(selector, value)` | `(text, text) -> void` | Define `textContent` (seguro contra XSS; proibido em expressão) |
| `dom:appendHtml(selector, html)` | `(text, text) -> void` | Insere HTML no fim via `insertAdjacentHTML('beforeend', ...)` (proibido em expressão) |
| `dom:appendCss(css)` | `text -> void` | Injeta `<style>` em `document.head` com deduplicação automática por conteúdo (proibido em expressão) |
| `dom:setCss(id, css)` | `(text, text) -> void` | Cria ou atualiza `<style data-trix-css="<id>">` em `document.head` (proibido em expressão) |
| `dom:remove(selector)` | `text -> void` | Remove o elemento do DOM se existir (`el?.remove()`; proibido em expressão) |
| `dom:value(selector)` | `text -> text` | Lê `.value` de `<input>`/`<select>`/`<textarea>` (`""` se ausente) |
| `dom:setValue(selector, value)` | `(text, text) -> void` | Escreve `.value` (proibido em expressão) |
| `dom:addClass(selector, cls)` | `(text, text) -> void` | Adiciona classe via `classList.add(cls)` (proibido em expressão) |
| `dom:removeClass(selector, cls)` | `(text, text) -> void` | Remove classe via `classList.remove(cls)` (proibido em expressão) |

#### Ações assíncronas com `AbortController` (`_ctrl.signal`)
| Comando Trix | Assinatura | Comportamento |
| --- | --- | --- |
| `dom:waitEvent(selector, event)` | `(text, text) -> text` | Aguarda o próximo evento `event` em `selector` e retorna `selector` (ou `""` se ausente ou abortado por `kill:`) |
| `dom:waitClick(selectors)` | `list<text> -> text` | Registra `{ signal, once: true }` em todos os seletores via `AbortController` filho vinculado a `_ctrl.signal`, resolve com o seletor clicado e remove todos os demais listeners imediatamente (ou `""` se abortado por `kill:`) |

```trix
modalConfirmacao(text: msg)(
  dom:appendCss('.trix-overlay{position:fixed;inset:0;background:rgba(0,0,0,.6);display:grid;place-items:center}.trix-modal{background:#18181b;color:#fff;padding:24px;border-radius:12px}')
  dom:appendHtml('body', '<div id="modal-bg" class="trix-overlay"><div class="trix-modal"><p>' msg '</p><button id="btn-ok">Confirmar</button><button id="btn-cancel">Cancelar</button></div></div>')
  attribute:escolha = dom:waitClick(['#btn-ok', '#btn-cancel'])
  dom:remove('#modal-bg')
  kill:modalConfirmacao()
)
```

### 6.4 Source Maps v3 (`.mjs.map`) (`v1.7.0`)

Para depuração fiel apontando erros e stack traces de volta ao código `.txr` original:

- **Codificador Base64 VLQ em Rust puro** (`src/codegen/sourcemap.rs`, zero crates externas).
- **Formato Source Map v3:** gera `<stem>.mjs.map` contendo `version: 3`, `file`, `sources`, `sourcesContent`, `names` e `mappings`, e adiciona `//# sourceMappingURL=<stem>.mjs.map` ao final do `.mjs`.
- **Cobertura:** mapeia declarações, blocos, funções `fn` e statements de volta para a linha/coluna do arquivo `.txr` original (incluindo arquivos trazidos via `import`, via `SourceMap::locate_span`).
- **Integração na CLI:** habilitado por padrão em `trix build`, `trix dev` e `trix run` (repassando `--enable-source-maps` ao Node.js). Pode ser desativado com a flag `--no-sourcemap`.

## 7. Exemplo Completo (calc.txr)

```trix
vars(
  num: v1, v2, result
  char: key
  bool: hasError
)

main(
  let (v1 / v2 = result)

  attribute:v1 = console:readNum('Value 1: ')
  attribute:v2 = console:readNum('Value 2: ')

  if v1 or v2 == 0 then
    attribute:hasError = true | console:printLine('Error: values cannot be 0.')
  else
    console:printLine('Result of ' v1 ' / ' v2 ' = ' result)
  end

  if hasError == true then kill:main()

  console:printLine('Press any key to exit...')
  attribute:key = console:readKey()
  console:printLine('You pressed: ' key)
)

load:main()
```

## 8. Convenções para o Compilador (`v1.9.0`)

- **Arquitetura Cargo Workspace (`v1.4.0`–`v1.9.0`):** o repositório é organizado como workspace mantendo o compilador principal `trix` (`trix-lang`, raiz) com **zero dependências externas**, e crates auxiliares isoladas em `crates/` (`crates/trix-lsp` para o servidor LSP, `crates/trix-desktop` para a casca desktop nativa com WebView e `crates/trix-wasm` para o acelerador WebAssembly opt-in).
- **Palavras reservadas (34):** `vars`, `num`, `text`, `char`, `bool`, `list`, `map`, `struct`, `let`, `attribute`, `if`, `then`, `else`, `end`, `or`, `and`, `not`, `while`, `for`, `in`, `break`, `continue`, `try`, `catch`, `throw`, `fn`, `return`, `import`, `extern`, `async`, `load`, `kill`, `true`, `false`. (`as` é contextual dentro de `extern`; `math`, `json`, `convert`, `file`, `time`, `http` e `dom` são nomes de módulo, não palavras reservadas; `text`, `list` e `map` também funcionam como nome de módulo quando seguidos de `:`.)
- **Delimitadores e operadores especiais:** `[` `]` (listas e indexação de lista/mapa), `.` (acesso a campo de `struct`), `..` (intervalo) e `->` (tipo de retorno de `fn`).
- **Ordem de fases:** `Loader (import graph + overlays + SourceMap) -> Lexer -> Parser (AST) -> Semantic/Type, Purity, Target, Definite-Return & Cycle Check -> Tree-Shaken JS Codegen (node | web) + Source Map v3 [+ opcional WebAssembly v1 para fn puras via --wasm]`.
- **Fora de escopo na v1.9.0 (planejado para `v2.0+`):** instruções Wasm SIMD, memória linear para `text`/`map`/`list<struct>` aninhado e GC Wasm.

## 9. CLI Oficial, Formatador, Dev Server, LSP, Desktop, Empacotamento, Wasm e Diagnósticos (`v1.9.0`)

### 9.1 Comandos da CLI
- `trix build <arquivo.txr> [saida.mjs] [--target=node|--target=web] [--no-sourcemap] [--wasm]` (e alias retrocompatível `trix <arquivo.txr> [saida.mjs] [--target=...] [--no-sourcemap] [--wasm]`): compila o arquivo e todos os seus `import` em um único bundle `.mjs` com tree-shaking do runtime (padrão `--target=node`), gera `<stem>.mjs.map` (salvo com `--no-sourcemap`) e, com `--wasm`, acelera `fn` puras escalares via WebAssembly v1 (`crates/trix-wasm`).
- `trix run <arquivo.txr> [saida.mjs] [--no-sourcemap] [--wasm]`: compila e executa o bundle no Node.js com `--enable-source-maps` (fallback para Bun), propagando `stdio` e exit code.
- `trix dev <arquivo.txr> [--port 3000] [--no-sourcemap] [--wasm]`: servidor de desenvolvimento em Rust puro (`std::net::TcpListener` + watcher por polling de mtime, zero crates externas). Compila com `--target=web`, serve os arquivos estáticos da pasta do projeto (incluindo `.mjs.map` e `.wasm`), monitora `.txr` (incluindo importados) + HTML/CSS, injeta script SSE (`/__trix_events`) para live reload automático e exibe erros `[E0xx]` no terminal sem derrubar o servidor.
- `trix lsp`: delega execução com `stdio` herdado para o binário `trix-lsp` (Language Server Protocol).
- `trix desktop <arquivo.txr> [--title "..."] [--width 1024] [--height 720]`: delega execução para o binário `trix-desktop` (casca desktop nativa com WebView sem servidor TCP).
- `trix package <arquivo.txr> [--name "..."] [--title "..."] [--width 1024] [--height 720] [--out <dir>] [--target appimage|dir]`: delega para `trix-desktop --package ...` gerando um aplicativo distribuível autocontido (`--target dir` ou `.AppDir` / `.AppImage` no Linux).
- `trix check [--json] [--target=node|--target=web] <arquivo.txr>`: executa `loader` + `semantic` sem emitir `.mjs`, retornando `exit 0` ou diagnósticos multi-arquivo (`[E0xx] arquivo:linha:coluna` + `^~~~` + `hint:`), ou JSON determinístico em `stdout`:
  `{ "ok": bool, "file": "...", "diagnostics": [{ "code": "E0xx", "file": "...", "line": 1, "column": 1, "message": "...", "hint": "..." | null }] }`, retornando `exit 0` quando `ok: true` e `exit 1` quando `ok: false`.
- `trix fmt <arquivo.txr>`: formata o arquivo in-place.
- `trix fmt --check <arquivo.txr>`: verifica se o arquivo já está formatado; retorna `exit 1` se divergir (uso em CI).
- `trix fmt --stdin`: lê código de `stdin` e escreve o código formatado em `stdout` (uso por editores como o VS Code sem gravar em disco).
- `trix --version` / `-V`: exibe `trix <versão>` (via `env!("CARGO_PKG_VERSION")`).
- `trix --help` / `-h`: exibe o resumo de uso de todos os subcomandos.

### 9.2 Estratégia do Formatador (`src/formatter.rs`)
- **Validação sintática prévia:** antes de formatar, valida o código com `Lexer` + `Parser`. Se houver erro léxico ou sintático, retorna erro sem modificar o arquivo.
- **Formatação estrutural sensível a strings e comentários:** percorre o código linha a linha respeitando strings `'...'` (incluindo escapes `\'` e `\\`) e comentários `<>`:
  - Indentação determinística de **2 espaços** baseada em profundidade de `(...)` e blocos `if`/`else`/`end` (mantendo `if` inline de uma linha sem aumentar indentação).
  - Espaçamento consistente fora de strings/comentários (ex.: remove espaços à direita, normaliza espaços múltiplos entre tokens quando seguro, garante espaço após vírgula).
  - **Preservação integral de comentários `<>`** (tanto linhas de comentário inteiras quanto comentários inline no fim da linha).
  - Colapsa múltiplas linhas em branco consecutivas para no máximo **1 linha em branco**.
  - Garante exatamente uma quebra de linha final `\n` e **idempotência** (`fmt(fmt(src)) == fmt(src)`).

### 9.3 Diagnósticos Estruturados (`E0xx` + `hint:`) (`v1.1.0`)
Cada erro emitido pelo compilador carrega `code` (`E0xx`), `file`, `line`, `column`, `message` e `hint: Option<String>`.

#### Faixas de código por fase
| Faixa | Fase | Exemplos |
| --- | --- | --- |
| `E001`–`E003` | Léxico | Caractere inválido / `{}` / `;`, aspas duplas `"..."`, string não fechada |
| `E010`–`E012` | Parser | Atribuição sem `attribute:`, literal de `struct` usando `:` em vez de `=`, token/estrutura inesperada |
| `E020`–`E022` | Loader (`import`) | Arquivo não encontrado / erro de leitura, ciclo de `import`, instrução executável no topo de módulo importado |
| `E030`–`E039` | Semântica | `E030` símbolo não declarado / shadowing / duplicado; `E031` tipo incompatível (incl. `+` com `text`); `E032` imutabilidade (parâmetro, `for`, `catch`, alvo de `let`); `E033` `vars`/`let` em escopo proibido (`if`/`while`/`for`/`try`/`catch`); `E034` pureza de `fn` / `let` (global, I/O ou ação assíncrona); `E035` ciclo em `let` ou `struct`; `E036` retorno ausente / `return` ou `break`/`continue` fora de contexto; `E037` aridade ou módulo/ação desconhecido; `E038` `struct` ou lista/mapa inválido (campo ausente/duplicado, `[]`/`map()`/`json:parse` sem contexto tipado); `E039` incompatibilidade de alvo (`file:*`/`console:read*` em `--target=web` ou `dom:*` em `--target=node`) |

#### Formato no terminal
```text
Erro semantico [E031] em app.txr:4:15: operador '+' aceita apenas 'num', mas recebeu 'text'
  attribute:msg = 'a' + 'b'
                  ^~~~~~~~~
  hint: Trix não concatena 'text' com '+'; use interpolação em console:printLine('a' 'b') ou text:join(['a', 'b'], '').
```

#### Sugestões cirúrgicas (`hint:`) obrigatórias
- Atribuição sem `attribute:` (`x = 5` → sugerir `attribute:x = 5`).
- Literal de `struct` com `:` em vez de `=` (`User(name: 'Ana')` → sugerir `User(name = 'Ana')`).
- Uso de `+` com `text` (avisar que `+` é exclusivo de `num` e sugerir interpolação em `console:printLine` ou `text:join`).
- Divergência entre `num`, `text`, `char` e `bool` (sugerir `convert:toText`, `convert:toNum` ou `convert:toBool`).
- Uso de globais ou I/O em `fn` pura ou fórmula `let`, e `vars(...)`/`let` dentro de `if`/`while`/`for`/`try`/`catch`.
- Uso de aspas duplas `"..."`, chaves `{}` ou ponto e vírgula `;` (sugerir `'...'`, `(...)` e, no caso de `{}` tentando criar mapa, `map(...)`).
- Chave inválida em `map<K, V>` (`list`/`struct`/`map` em `K` → sugerir tipo primitivo `text`, `num`, `char` ou `bool`) e uso de `json:stringify`/`json:parse` com `map<K, V>` onde `K != text`.

### 9.4 Language Server Protocol (`trix-lsp`) (`v1.4.0`)
Implementado na crate isolada `crates/trix-lsp` (dependendo da lib local `trix`, `lsp-server`, `lsp-types`, `serde` e `serde_json` — **síncrono, sem `tokio`**), mantendo o compilador `trix` com zero dependências externas:

- **Overlays em memória:** `trix::loader::load_program_with_overlays(entry_path, &overlays)` substitui o conteúdo de arquivos abertos no editor sem precisar gravar em disco, preservando `import` transitivo e `SourceMap`.
- **Posições UTF-8 ↔ UTF-16:** conversão rigorosa de offsets em bytes UTF-8 para `(line, character)` em unidades UTF-16 (e vice-versa), garantindo precisão em comentários e strings com acentos.
- **Recursos LSP suportados (JSON-RPC sobre `stdio`):**
  - `textDocument/publishDiagnostics`: disparado em `didOpen`, `didChange` e `didSave` usando o buffer em memória, exibindo código `E0xx` + `hint:` e publicando diagnósticos por arquivo (incluindo módulos importados).
  - `textDocument/hover`: exibe tipos de variáveis (`vars` globais/locais, parâmetros, `for`/`catch`), campos de `struct`, assinaturas de `fn`, blocos e declarações `extern`.
  - `textDocument/definition`: navega até declarações de `struct`, `fn`, blocos, `vars` e funções `extern`, inclusive entre múltiplos arquivos importados.
  - `textDocument/completion`: autocomplete contextual para os 11 módulos da stdlib após `:` (`console:`, `list:`, `map:`, `math:`, `text:`, `json:`, `convert:`, `file:`, `time:`, `http:`, `dom:`), funções de módulos `extern` após `<alias>:`, campos de `struct` após `.` e símbolos no escopo.
  - `textDocument/formatting`: delega diretamente para `trix::formatter::format_source`.

### 9.5 Casca Desktop Nativa (`trix-desktop`) (`v1.5.0`)
Implementada na crate isolada `crates/trix-desktop` usando `tao` + `wry` (WebKitGTK 4.1 no Linux, WebView2 no Windows, WKWebView no macOS) e a lib local `trix`, mantendo o compilador principal com zero dependências externas:

- **Compilação automática:** compila `<arquivo.txr>` com `--target=web` para `<project_root>/dist/<stem>.mjs` antes de abrir a janela.
- **Protocolo customizado (`trix://localhost/...`):** serve `index.html` e os assets locais de `project_root` diretamente via custom protocol do `wry` (zero portas TCP / sem servidor HTTP externo), com decodificação `%XX`, proteção estrita contra path traversal (`403 Forbidden`) e MIME types corretos (`text/html`, `text/javascript`, `text/css`, `application/json`, `image/*`, etc.).
- **Janela nativa configurável:** aceita `--title "..."`, `--width 1024` e `--height 720`, com suporte a DevTools em builds debug (`cfg!(debug_assertions)`).
- **Ponte IPC mínima (`window.trixDesktop`):** injetada via script de inicialização e tratada pelo `ipc_handler` do `wry` (zero `serde` ou JSON manual simples e validado):
  - `window.trixDesktop.setTitle(title)` — atualiza o título da janela nativa.
  - `window.trixDesktop.close()` — fecha a janela e encerra o app.
  - `window.trixDesktop.storageSave(key, value)` / `window.trixDesktop.storageLoad(key)` — persistência local segura no diretório de dados do app com sanitização estrita de chave (apenas `[A-Za-z0-9_-]`, evitando path traversal).

### 9.6 Empacotamento Nativo (`trix package`) (`v1.7.1`)
Transforma qualquer projeto Trix (`--target=web` + assets estáticos) em um aplicativo distribuível com um único comando, mantendo o compilador principal `trix` com zero dependências externas:

- **Modo runtime empacotado do `trix-desktop`:**
  - Suporta `--resources <dir>` explícito ou autodetecção ao lado do executável (`trix-app.json` + pasta `resources/`).
  - Quando em modo empacotado, **não exige** `.txr` nem recompilação em runtime: carrega `title`, `width`, `height` e `entry` de `trix-app.json` e serve `resources/` diretamente via protocolo `trix://localhost/...`.
- **Cópia segura de assets:**
  - Compila `<arquivo.txr>` com `--target=web` (via `generate_with_options`, preservando reescrita relativa de `extern` e Source Map v3 `dist/<stem>.mjs.map`).
  - Copia `index.html`, `dist/<stem>.mjs` (e `.map`), CSS, módulos JS `extern`, imagens, fontes e subpastas de assets estáticos para `resources/`.
  - Ignora explicitamente `.txr`, `.git/`, `target/`, `node_modules/` e o próprio diretório `--out` (evitando recursão ou vazamento de código-fonte).
- **Alvo `--target dir` (portável):**
  - Gera `<out>/<slug>/` contendo o executável `<slug>` (cópia de `trix-desktop`), `trix-app.json`, `resources/` e `trix-icon.png` (reusando o ícone oficial TX embutido).
- **Alvo `--target appimage` (Linux):**
  - Monta a estrutura completa `<out>/<slug>.AppDir/`:
    - `AppRun` (permissão `0755`)
    - `<slug>.desktop` (`Type=Application`, `Exec=`, `Icon=`, `StartupWMClass=`)
    - `<slug>.png` e `.DirIcon`
    - `usr/bin/<slug>`
    - `usr/share/applications/<slug>.desktop`
    - `usr/share/icons/hicolor/256x256/apps/<slug>.png` (ícone oficial TX)
    - `usr/share/<slug>/resources/` e `usr/share/<slug>/trix-app.json`
  - Se `appimagetool` estiver instalado no `PATH`, executa automaticamente para gerar `<out>/<slug>.AppImage`; caso contrário, mantém o `AppDir` pronto e imprime a instrução exata para gerar o `.AppImage`.
- **Distribuição multiplataforma via CI (`.github/workflows/package.yml`):**
  - Matriz `ubuntu-latest` (`.AppImage`), `windows-latest` (`.msi`) e `macos-latest` (`.dmg`) disparada em tags `v*` e `workflow_dispatch`.

### 9.7 Acelerador WebAssembly Opt-in (`crates/trix-wasm` / `--wasm`) (`v1.8.0`)
Compila automaticamente as funções `fn` puras escalares do `.txr` para um módulo binário **WebAssembly v1** em Rust puro (sem `wasm-bindgen`, `rustc` ou `emscripten` no ambiente do usuário), mantendo o compilador principal `trix` com zero dependências externas:

- **Crate isolada zero-dep (`crates/trix-wasm`):**
  - Novo membro do workspace (`members = [".", "crates/trix-lsp", "crates/trix-desktop", "crates/trix-wasm"]`), com `[dependencies]` contendo apenas `trix = { package = "trix-lang", version = "1.8.2", path = "../.." }`.
  - Emissor binário WebAssembly v1 (`\0asm\x01\0\0\0`) em Rust puro cobrindo seções `Type`, `Function`, `Export` e `Code`, codificação LEB128 (signed/unsigned) e IEEE 754 `f64`.
- **Mapeamento de tipos e subconjunto acelerado:**
  - `num -> f64`, `bool -> i32`.
  - Operações: aritmética (`+`, `-`, `*`, `/`, `%` exato JS via `a - f64.trunc(a / b) * b`), unário `-`, comparações (`==`, `!=`, `<`, `<=`, `>`, `>=`), lógicas com curto-circuito (`and`, `or`, `not`), `if`/`else if`/`else`, `while`, `for (i in a..b)` numérico (preservando incremento em `continue`), `break`/`continue`, `vars(...)` locais, `return`, chamadas diretas/recursivas entre `fn` Wasm e intrínsecos `math:` (`sqrt`, `abs`, `floor`, `ceil`, `min`, `max`).
- **Fallback automático seguro (análise de ponto fixo):**
  - Qualquer `fn` que utilize tipos não-escalares (`text`, `list`, `map`, `struct`), `try`/`catch`/`throw`, `json:`, `convert:` ou chame outra `fn` não elegível permanece automaticamente no fallback JavaScript sem quebrar a compilação.
- **Integração transparente com `.mjs` (`--wasm`):**
  - O binário `trix-wasm` (invocado via `trix build|run|dev --wasm`) gera `<out>.wasm` em disco e embute os bytes no `.mjs` (Base64 + top-level `await WebAssembly.instantiate`), substituindo os corpos de `_fn_<nome>` elegíveis por wrappers que delegam para `_wasmExports.<nome>` (com conversão `Boolean(...)` quando o retorno é `bool`).
  - Funciona de forma transparente em **Node.js, Bun, navegador (`--target=web`) e `trix-desktop`**, mantendo `dom:`, `extern`, `let`, `load:`/`kill:` e Source Maps v3 compatíveis.
- **Otimizações no codegen JS padrão:**
  - Emissão direta de `Math.sqrt`, `Math.abs`, `Math.floor`, `Math.ceil`, `Math.round`, `Math.min`, `Math.max` e `Math.pow` (sem wrapper `_math.*`) e *constant folding* numérico simples (`+`, `-`, `*`, `/`, `%` sobre literais).
- **Otimizações de `%` (resto) e loops numéricos em `crates/trix-wasm` (`v1.8.2`):**
  - *Fast-paths* seguros para divisores constantes finitos não-zero (incluindo multiplicação recíproca exata para potências de 2), comparações `(a % b) == 0` / `(a % b) != 0` (eliminando o ramo `-0` quando descartado pela igualdade IEEE 754) e *constant folding* numérico finito dentro do emissor Wasm.
  - Em loops `for`/`while` numéricos com limites inteiros/finitos e `i = i + 1` (ex.: crivo/divisão por tentativa em `primes`), redução de branches redundantes dentro do caminho quente (sem `if |b| == Infinity` quando `b` já é provado finito em `for` ou constante), mantendo **100% de paridade `Object.is` com JavaScript** em `NaN`, `Infinity`, `-0`, negativos, decimais e `% 0`.
- **Memória linear WebAssembly (`memory`) para `list<num>` e `struct` escalar (`v1.9.0`):**
  - **Seções sob demanda:** `Import` (`env.oob` lançando `RangeError`), `Memory` (exportada como `memory`, 1 página inicial de 64 KiB com `memory.grow` automático) e `Global` (`__heap_ptr` mutável `i32`, alocador bump alinhado a 8 bytes via `__trix_alloc` / `__trix_reset_heap`) são emitidas **apenas** quando houver pelo menos uma `fn` elegível que utilize memória linear (mantendo módulos puramente escalares intactos).
  - **Layout binário alinhado:**
    - `list<num>`: ponteiro `i32` para header de 16 bytes `{ data_ptr: i32 @0, len: i32 @4, cap: i32 @8 }` + array contíguo de `f64` alinhado a 8 bytes.
    - `struct` escalar (todos os campos `num` ou `bool`): ponteiro `i32` para bloco fixo alinhado a 8 bytes (`num`: 8 B alinhado a 8; `bool`: 4 B alinhado a 4).
  - **Operações suportadas em Wasm:** literais `[...]` / `[]` (`list<num>`) e `Struct(...)` / `Struct()`, leitura/escrita indexada (`xs[i]`, `attribute:xs[i] = val`) com checagem exata de inteiro e limites (`env.oob` → `RangeError`), acesso/escrita de campos (`s.campo`, `attribute:s.campo = val`), `list:len(xs)`, `list:push(xs, val)` (com crescimento `cap * 2`), `for (x in xs)` sobre `list<num>`, e chamadas entre `fn` Wasm passando/retornando `list<num>` e `struct` escalar.
  - **Fallback automático mantido:** `text`, `char`, `map`, `list<T>` não-`num`, `struct` com campos não-escalares, `try`/`catch`/`throw`, `json:`, `convert:` (e `fn` que os chamem transitivamente) permanecem em JavaScript.
  - **Ponte JS ↔ Wasm (zero `Buffer.from`, zero `node:*`):** os wrappers gerados no `.mjs` usam `DataView` / `Float64Array` sobre `_wasmExports.memory.buffer`, empilhando argumentos `list<num>`/`struct` no heap bump (controlado por `_wasmDepth` para suportar chamadas reentrantes/recursivas sem corrupção), convertendo o retorno de volta para objetos/arrays JS e resetando `__heap_ptr` em `finally` quando `_wasmDepth === 0`. Funciona igualmente em `--target=node`, `--target=web` e `trix-desktop`.
