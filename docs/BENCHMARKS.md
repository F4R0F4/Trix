# Benchmarks da Trix (`v1.9.0`)

Comparativo de desempenho de CPU medindo a **Trix (`v1.9.0` — modo JS otimizado e acelerador WebAssembly `--wasm` com memória linear para `list<num>` e `struct` escalar)** em dois runtimes (**Bun** e **Node.js**) contra linguagens/runtimes populares executados localmente na mesma máquina.

> [!NOTE]
> Estes resultados representam **microbenchmarks sintéticos de CPU** (simulação em memória linear com `list<num>`/`struct`, recursão, laços aritméticos e raytracing 3D em ponto flutuante) em uma máquina local. O desempenho real varia conforme o tipo de carga (I/O, memória, strings, concorrência), versão do runtime e hardware.

---

## v1.9.0 — Memória Linear WebAssembly (`list<num>` e `struct`)

A **`v1.9.0`** expande o acelerador `--wasm` (`crates/trix-wasm`, 100% Rust zero-dep) com **memória linear WebAssembly** (`memory 0`, bump allocator alinhado a 8 bytes com `memory.grow` automático e reset de heap por chamada de topo), habilitando a compilação nativa de funções `fn` que manipulam **`list<num>`** (`[]`, `[...]`, `list:push`, `list:len`, `xs[i]`, `for (x in xs)`) e **`struct` escalar** (`num`/`bool`, construtores nomeados/padrão, leitura e escrita de campos), com paridade estrita de `RangeError` via import `env.oob` e ponte JS ↔ Wasm compatível com Node.js, Bun e `--target=web` standalone (Base64 + `DataView`). Módulos puramente escalares (`fib`, `primes`, `ray3d`) continuam sem emitir seções `Import`/`Memory`/`Global`.

### Metodologia (`v1.9.0`)

- **Máquina:** `13th Gen Intel(R) Core(TM) i5-1335U`, Linux `x86_64` (Arch Linux)
- **Runtimes:** `Bun 1.4.5`, `Node.js v26.15.0`
- **Regras:** **mediana de 5 execuções** (e mediana de 5 builds `--no-sourcemap`), validando saída exata em 100% das execuções:
  1. **`particles.txr` (`list<num>` + `struct Vec3`, novo na `v1.9.0`):** `simParticles(2000, 4000)` criando `list<num>` com `list:push`, atualizando `xs[i]` e `v.x`/`v.y`/`v.z`/`v.active` em 8.000.000 iterações e somando via `for (x in xs)` → `106712642031`
  2. **`fib(38)`** → `39088169`
  3. **Primos ≤ `200.000`** (`isPrime` + `countPrimes` + `sumPrimes`, mesma assinatura da `v1.8.0`/`v1.8.2`) → `17984 1709600813`
  4. **`ray3d.txr`** (`240 × 135 × 20` frames) → `92454615`

### Benchmark 1 — `particles` (`list<num>` + `struct Vec3`, `2000 × 4000`, `v1.9.0`)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| JS puro (Bun 1.4.5) | 38.08 | — | 1.00× |
| Trix (JS opt, Bun 1.4.5) | 42.36 | 1.00× | 0.90× |
| **Trix (`--wasm`, Bun 1.4.5)** | **47.85** | **0.89×** | **0.80×** |
| JS puro (Node.js v26.15.0) | 57.29 | — | 1.00× |
| Trix (JS opt, Node.js v26.15.0) | 76.58 | 1.00× | 0.75× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **108.59** | **0.71×** | **0.53×** |

- **Análise (`particles`):** `Trix --wasm` executa 100% da simulação em memória linear Wasm (`.wasm` de apenas `1.23 KB`, `.mjs` menor que o modo JS opt: `2.79 KB` vs `3.56 KB`) com **checksum exato idêntico (`106712642031`)** nos 6 alvos. Como cada acesso `xs[i]` invoca os helpers `__trix_list_get`/`__trix_list_set` com checagem estrita de `RangeError` (`idx >= 0 && idx < len && idx == trunc(idx)`) em 16 milhões de acessos — enquanto V8/JSC fazem *bounds-check hoisting* em loops JS — o modo `--wasm` paga o custo da chamada + validação por acesso; o *inlining* com *fast-path* via `u32_ranges` fica como otimização natural para versões futuras.

### Benchmark 2 — `fib(38)` (recursão escalar, `v1.9.0`)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **207.34** | **1.06×** | **1.01×** |
| JS puro (Bun 1.4.5) | 209.97 | — | 1.00× |
| Trix (JS opt, Bun 1.4.5) | 219.73 | 1.00× | 0.96× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **243.96** | **1.28×** | **1.28×** |
| Trix (JS opt, Node.js v26.15.0) | 311.31 | 1.00× | 1.00× |
| JS puro (Node.js v26.15.0) | 312.40 | — | 1.00× |

### Benchmark 3 — Primos ≤ `200.000` (laços com `%`, `v1.9.0`)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **30.10** | **1.06×** | **1.14×** |
| Trix (JS opt, Bun 1.4.5) | 31.95 | 1.00× | 1.07× |
| JS puro (Bun 1.4.5) | 34.25 | — | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **52.06** | **1.21×** | **1.09×** |
| JS puro (Node.js v26.15.0) | 56.77 | — | 1.00× |
| Trix (JS opt, Node.js v26.15.0) | 62.87 | 1.00× | 0.90× |

### Benchmark 4 — `ray3d` (`240 × 135 × 20` frames, `v1.9.0`)

| Alvo / Runtime | Mediana (ms) | FPS | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **37.75** | **529.8** | **1.83×** | **1.91×** |
| Trix (JS opt, Bun 1.4.5) | 68.99 | 289.9 | 1.00× | 1.04× |
| JS puro (Bun 1.4.5) | 72.05 | 277.6 | — | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **75.27** | **265.7** | **1.28×** | **1.31×** |
| Trix (JS opt, Node.js v26.15.0) | 96.59 | 207.1 | 1.00× | 1.02× |
| JS puro (Node.js v26.15.0) | 98.85 | 202.3 | — | 1.00× |

### Tempo de Build e Tamanho dos Artefatos (`v1.9.0`, `--no-sourcemap`, mediana de 5 builds)

| Benchmark | Modo | Build (ms) | `.mjs` | `.wasm` | Total |
| --- | --- | ---: | ---: | ---: | ---: |
| `particles` | JS opt | 1.07 | 3647 B (3.56 KB) | — | 3.56 KB |
| `particles` | **`--wasm`** | **1.88** | **2856 B (2.79 KB)** | **1262 B (1.23 KB)** | **4.02 KB** |
| `fib(38)` | JS opt | 1.00 | 742 B | — | 742 B |
| `fib(38)` | **`--wasm`** | **2.03** | **899 B** | **84 B** | **983 B** |
| `primes` | JS opt | 1.18 | 1700 B | — | 1.66 KB |
| `primes` | **`--wasm`** | **1.77** | **1556 B** | **373 B** | **1.88 KB** |
| `ray3d` | JS opt | 1.79 | 11288 B (11.02 KB) | — | 11.02 KB |
| `ray3d` | **`--wasm`** | **2.49** | **4578 B (4.47 KB)** | **2667 B (2.60 KB)** | **7.08 KB (-36%)** |

---

## Histórico — v1.8.2 — Otimização de `%` e loops numéricos no `--wasm`

A **`v1.8.2`** introduz otimizações direcionadas no emissor WebAssembly (`crates/trix-wasm/src/compiler.rs`), preservando **100% de paridade `Object.is` com JavaScript** (`NaN`, `Infinity`, `-0`, negativos, decimais e `% 0`):

1. **Fast-paths seguros para `%` (resto):**
   - `a % b == 0` / `a % b != 0`: elimina o ramo de preservação do sinal de `-0` (`f64.copysign`) quando o resultado é consumido apenas por comparação de igualdade IEEE 754 (`-0 == +0`).
   - Divisores constantes finitos não-zero (incluindo multiplicação recíproca exata para potências de 2) e ausência do guard `|b| == Infinity` quando o divisor é provado finito.
   - **Análise `u32_ranges` (`i32.rem_u`):** quando dividendo e divisor são provados inteiros `u32` (ex.: variáveis de `for` numérico com limites constantes), o emissor gera `i32.rem_u` nativo diretamente em WebAssembly.
   - **Constant folding estritamente finito** no compilador Wasm.

### Metodologia (`v1.8.2`)

- **Máquina:** `13th Gen Intel(R) Core(TM) i5-1335U`, Linux `x86_64` (Arch Linux)
- **Runtimes:** `Bun 1.4.5`, `Node.js v26.15.0`
- **Regras:** **mediana de 5 execuções**, usando **exatamente os mesmos arquivos `.txr`/`.mjs` da `v1.8.0`** (incluindo a mesma assinatura `isPrime(num: n)` + `countPrimes` + `sumPrimes` em `primes.txr`), validando saída exata em 100% das execuções:
  1. **`fib(38)`** → `39088169`
  2. **Primos ≤ `200.000`** (`isPrime` + `countPrimes` + `sumPrimes`, mesma assinatura da `v1.8.0`) → `17984 1709600813`
  3. **`ray3d.txr`** (`240 × 135 × 20` frames) → `92454615`

### Benchmark 1 — `fib(38)` (recursão escalar, `v1.8.2`)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **206.02** | **1.02×** | **1.01×** |
| JS puro (Bun 1.4.5) | 208.87 | — | 1.00× |
| Trix (JS opt, Bun 1.4.5) | 209.29 | 1.00× | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **256.96** | **1.21×** | **1.21×** |
| JS puro (Node.js v26.15.0) | 310.31 | — | 1.00× |
| Trix (JS opt, Node.js v26.15.0) | 311.53 | 1.00× | 1.00× |

### Benchmark 2 — Primos ≤ `200.000` (laços com `%`, mesma assinatura da `v1.8.0`)

| Alvo / Runtime | `v1.8.2` (ms) | `v1.8.0` (ms) | Delta vs `v1.8.0` | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **29.85** | 36.15 | **-17.4% (1.21×)** | **1.02×** | **1.05×** |
| Trix (JS opt, Bun 1.4.5) | 30.49 | 32.20 | -5.3% | 1.00× | 1.03× |
| JS puro (Bun 1.4.5) | 31.34 | 30.78 | +1.8% | — | 1.00× |
| Trix (JS opt, Node.js v26.15.0) | 51.71 | 50.86 | +1.7% | 1.00× | 1.02× |
| JS puro (Node.js v26.15.0) | 52.97 | 55.78 | -5.0% | — | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **55.11** | 65.50 | **-15.9% (1.19×)** | **0.94×** | **0.96×** |

- **Destaque da `v1.8.2`:** na `v1.8.0`, `Trix --wasm` ficava atrás do JS em `primes` (`36.15 ms` Bun / `65.50 ms` Node) devido ao custo completo de `%` IEEE 754 em cada iteração. Com os fast-paths da `v1.8.2`, **`Trix --wasm` caiu `-17.4%` no Bun (`29.85 ms`, agora mais rápido que Trix JS e JS puro!) e `-15.9%` no Node.js (`55.11 ms`, encostando no JS puro mesmo com o custo fixo de instanciação Wasm)** — além de reduzir o binário `.wasm` de `412 B` para **`373 B` (`-9.5%`)**.

### Benchmark 3 — `ray3d` (`240 × 135 × 20` frames, `v1.8.2`)

| Alvo / Runtime | Mediana (ms) | FPS | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **31.42** | **636.5** | **1.86×** | **1.92×** |
| **Trix (`--wasm`, Node.js v26.15.0)** | **57.84** | **345.8** | **1.30×** | **1.33×** |
| Trix (JS opt, Bun 1.4.5) | 58.48 | 342.0 | 1.00× | 1.03× |
| JS puro (Bun 1.4.5) | 60.32 | 331.6 | — | 1.00× |
| Trix (JS opt, Node.js v26.15.0) | 75.26 | 265.7 | 1.00× | 1.02× |
| JS puro (Node.js v26.15.0) | 76.67 | 260.9 | — | 1.00× |

### Tempo de Build e Tamanho dos Artefatos (`v1.8.2`, `--no-sourcemap`, mediana de 5 builds)

| Benchmark | Modo | Build (ms) | `.mjs` | `.wasm` | Total |
| --- | --- | ---: | ---: | ---: | ---: |
| `fib(38)` | JS opt | 0.86 | 742 B | — | 742 B |
| `fib(38)` | **`--wasm`** | **1.51** | **899 B** | **84 B** | **983 B** |
| `primes` | JS opt | 0.90 | 1700 B | — | 1.66 KB |
| `primes` | **`--wasm`** | **1.54** | **1556 B** | **373 B (-9.5%)** | **1.88 KB** |
| `ray3d` | JS opt | 1.36 | 11288 B (11.02 KB) | — | 11.02 KB |
| `ray3d` | **`--wasm`** | **1.99** | **4578 B (4.47 KB)** | **2667 B (2.60 KB)** | **7.08 KB (-36%)** |

---

## Histórico — v1.8.0 — Acelerador WebAssembly (`--wasm`)

A partir da **`v1.8.0`**, a Trix introduz:
1. **Otimizações no codegen JS padrão (`src/codegen/javascript.rs`):** chamadas `math:*` simples emitidas diretamente como `Math.floor`/`Math.sqrt`/`Math.abs`/`Math.min`/`Math.max`/etc. (sem wrapper `_math`) e *constant folding* de expressões aritméticas literais.
2. **Acelerador WebAssembly v1 opt-in (`crates/trix-wasm`, flag `--wasm` em `trix build`, `trix run`, `trix dev` e `trix-desktop`):** compilador **100% Rust zero-dep** que compila funções puras escalares (`num`/`bool`) diretamente para `.wasm` nativo (com fallback transparente para JS em funções com `text`/`list`/`map`/`struct`/`try`/`throw`).

### Metodologia (`v1.8.0`)

- **Máquina:** `13th Gen Intel(R) Core(TM) i5-1335U`, Linux `x86_64` (Arch Linux)
- **Runtimes:** `Bun 1.4.5`, `Node.js v26.15.0`, `gcc 16.2.1`, `g++ 16.2.1`, `rustc 1.100.1`, `go 1.27.5`, `LuaJIT 2.1`, `Python 3.14.10`
- **Regras:** **mediana de 5 execuções** (Python 3 no `ray3d`: mediana de 3), validando saída exata em 100% das execuções:
  1. **`fib(38)`** → `39088169`
  2. **Primos ≤ `200.000`** (`isPrime` + `countPrimes` + `sumPrimes`, 100% escalar elegível a Wasm) → `17984 1709600813`
  3. **`ray3d.txr`** (raytracer 3D com esferas, reflexão, iluminação difusa/especular e sombras — `240 × 135 × 20` frames) → `92454615`

### Benchmark 1 — `fib(38)` (recursão escalar)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| **Trix (`--wasm`, Bun 1.4.5)** | **197.89** | **1.01×** | **1.05×** |
| Trix (JS opt, Bun 1.4.5) | 198.97 | 1.00× | 1.04× |
| JS puro (Bun 1.4.5) | 207.81 | — | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **260.69** | **1.24×** | **1.26×** |
| Trix (JS opt, Node.js v26.15.0) | 323.87 | 1.00× | 1.01× |
| JS puro (Node.js v26.15.0) | 327.79 | — | 1.00× |

### Benchmark 2 — Primos ≤ `200.000` (laços com módulo `%`)

| Alvo / Runtime | Mediana (ms) | Speedup vs Trix JS | Speedup vs JS puro |
| --- | ---: | ---: | ---: |
| JS puro (Bun 1.4.5) | 30.78 | — | 1.00× |
| Trix (JS opt, Bun 1.4.5) | 32.20 | 1.00× | 0.96× |
| **Trix (`--wasm`, Bun 1.4.5)** | **36.15** | **0.89×** | **0.85×** |
| Trix (JS opt, Node.js v26.15.0) | 50.86 | 1.00× | 1.10× |
| JS puro (Node.js v26.15.0) | 55.78 | — | 1.00× |
| **Trix (`--wasm`, Node.js v26.15.0)** | **65.50** | **0.78×** | **0.85×** |

> [!TIP]
> **Por que `--wasm` é opt-in:** em cargas muito curtas (~30 ms) dominadas por resto inteiro (`n % d`), o WebAssembly v1 não possui instrução nativa `f64.rem` (emulando IEEE-754 via `a - trunc(a / b) * b`) além do custo fixo de leitura/instanciação do `.wasm` (~4–14 ms), enquanto os JITs V8/JSC especializam inteiros SMI em JS. Já em cargas intensivas de ponto flutuante (`ray3d`) ou recursão profunda (`fib(38)` no Node.js), `--wasm` entrega ganhos expressivos.

### Benchmark 3 — `ray3d` (`240 × 135 × 20` frames, raytracer 3D em ponto flutuante)

| # | Alvo / Runtime | Mediana (ms) | FPS | Speedup vs Trix JS | Speedup vs JS puro |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | C (`gcc -O3`) | 17.06 | 1172.2 | — | — |
| 2 | C++ (`g++ -O3`) | 21.36 | 936.4 | — | — |
| 3 | Rust (`rustc -C opt-level=3`) | 27.47 | 728.1 | — | — |
| 4 | **Trix (`--wasm`, Bun 1.4.5)** | **28.45** | **703.0** | **2.06×** | **2.30×** |
| 5 | Go (`go build`) | 29.09 | 687.5 | — | — |
| 6 | LuaJIT (`2.1`) | 58.52 | 341.8 | — | — |
| 7 | Trix (JS opt, Bun 1.4.5) | 58.53 | 341.7 | 1.00× | 1.12× |
| 8 | JS puro (Bun 1.4.5) | 65.39 | 305.9 | — | 1.00× |
| 9 | **Trix (`--wasm`, Node.js v26.15.0)** | **66.06** | **302.8** | **1.21×** | **1.30×** |
| 10 | Trix (JS opt, Node.js v26.15.0) | 80.25 | 249.2 | 1.00× | 1.07× |
| 11 | JS puro (Node.js v26.15.0) | 86.20 | 232.0 | — | 1.00× |
| 12 | Python 3 (`3.14.10`) | 945.01 | 21.2 | — | — |

- Com `--wasm` no Bun, a **Trix (`28.45 ms` / `703.0 FPS`)** sobe para o **4º lugar geral**, superando **Go (`29.09 ms`)**, **LuaJIT (`58.52 ms`, 2.06×)**, **Trix JS (`58.53 ms`, 2.06×)**, **JS puro (`65.39 ms`, 2.30×)** e **Python 3 (`945.01 ms`, 33.2×)** — ficando a menos de 4% do **Rust `-O3` (`27.47 ms`)**.

### Tempo de Build e Tamanho dos Artefatos (`--no-sourcemap`, mediana de 5 builds)

| Benchmark | Modo | Build (ms) | `.mjs` | `.wasm` | Total |
| --- | --- | ---: | ---: | ---: | ---: |
| `fib(38)` | JS opt | 0.87 | 742 B | — | 742 B |
| `fib(38)` | **`--wasm`** | **1.53** | **899 B** | **84 B** | **983 B** |
| `primes` | JS opt | 0.90 | 1700 B | — | 1.66 KB |
| `primes` | **`--wasm`** | **1.62** | **1608 B** | **412 B** | **1.97 KB** |
| `ray3d` | JS opt | 1.38 | 11288 B (11.02 KB) | — | 11.02 KB |
| `ray3d` | **`--wasm`** | **2.04** | **4586 B (4.48 KB)** | **2672 B (2.61 KB)** | **7.09 KB (-36%)** |

---

## Histórico — Comparativo amplo (`v1.6.0`, 13 linguagens/runtimes)

Comparativo original de CPU medindo a **Trix (`v1.6.0`)** em dois runtimes (**Bun** e **Node.js**) contra 11 linguagens/runtimes populares executados localmente na mesma máquina.

---

## Ambiente

- **CPU:** `13th Gen Intel(R) Core(TM) i5-1335U`
- **Sistema:** Linux `x86_64` (Arch Linux)
- **Compiladores / Runtimes testados:**
  - `gcc`: `gcc (GCC) 16.2.1 20261122`
  - `g++`: `g++ (GCC) 16.2.1 20261122`
  - `rustc`: `rustc 1.100.1 (20ddd0171 2026-11-25)`
  - `go`: `go version go1.27.5-X:nodwarf5 linux/amd64`
  - `bun`: `1.4.5`
  - `node`: `v26.15.0`
  - `trix`: `trix 1.6.0`
  - `luajit`: `LuaJIT 2.1.1795877850`
  - `lua`: `Lua 5.5.1`
  - `python3`: `Python 3.14.10`
  - `perl`: `Perl 5.44.0` (`v5.44.0`)
  - `gawk`: `GNU Awk 5.4.2`

---

## Metodologia

- **Teste 1 — CPU / Recursão (`fib(38)`):** cálculo recursivo ingênuo de Fibonacci (`n <= 1 ? n : fib(n - 1) + fib(n - 2)`), validando saída exata **`39088169`** em todas as execuções.
- **Teste 2 — Loop / Aritmética (primos ≤ `200.000`):** contagem e soma de todos os números primos até `200.000` via divisão por tentativa (`d * d <= n`), validando saída exata **`17984 1709600813`** em todas as execuções.
- **Regras de medição:**
  - **Mediana de 3 execuções** por teste e por linguagem/runtime.
  - Linguagens compiladas usaram otimização máxima (`gcc -O3`, `g++ -O3`, `rustc -C opt-level=3`, `go build`).
  - O **tempo de build** (soma da compilação/transpilação de `fib` + `primos`) foi medido separadamente do tempo de execução.
  - A Trix gerou exatamente o mesmo `.mjs` para rodar tanto no **Bun** quanto no **Node.js**.

---

## Resultados (ordenado do mais rápido ao mais lento pelo total)

| # | Linguagem / Runtime | `fib(38)` (ms) | Primos ≤ 200k (ms) | Total (ms) | Build (ms) | Fator vs Trix (Node.js) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | C (`gcc -O3`) | 44.52 | 11.80 | 56.32 | 190.03 | 0.16x |
| 2 | C++ (`g++ -O3`) | 52.06 | 14.81 | 66.88 | 815.32 | 0.18x |
| 3 | Rust (`rustc -C opt-level=3`) | 96.73 | 12.10 | 108.84 | 316.99 | 0.30x |
| 4 | Go (`go build`) | 169.99 | 21.94 | 191.94 | 2989.89 | 0.53x |
| 5 | LuaJIT (`2.1`) | 213.99 | 13.34 | 227.33 | — | 0.63x |
| 6 | JavaScript (`Bun 1.4.5`) | 229.68 | 20.14 | 249.81 | — | 0.69x |
| 7 | **Trix (`Bun 1.4.5`)** | **237.04** | **20.15** | **257.19** | **5.26** | **0.71x** |
| 8 | **Trix (`Node.js v26.15.0`)** | **321.68** | **41.40** | **363.08** | **2.24** | **1.00x** |
| 9 | JavaScript (`Node.js v26.15.0`) | 344.06 | 36.17 | 380.23 | — | 1.05x |
| 10 | Lua (`5.5.1`) | 1831.33 | 94.23 | 1925.56 | — | 5.30x |
| 11 | Python 3 (`3.14.10`) | 3897.55 | 404.78 | 4302.33 | — | 11.85x |
| 12 | GNU Awk (`5.4.2`) | 8253.01 | 633.89 | 8886.89 | — | 24.48x |
| 13 | Perl (`5.44.0`) | 10652.37 | 258.88 | 10911.25 | — | 30.05x |

---

## Código Trix (`.txr`) utilizado

### Teste 1: `fib.txr`

```trix
fn fib(num: n) -> num (
  if n <= 1 then return n
  return fib(n - 1) + fib(n - 2)
)

main(
  console:printLine((fib(38)))
)

load:main()
```

### Teste 2: `primes.txr`

```trix
struct PrimeStats(
  num: count
  num: sum
)

fn isPrime(num: n) -> bool (
  vars(
    num: d
  )
  attribute:d = 2
  while (d * d <= n) (
    if n % d == 0 then return false
    attribute:d = d + 1
  )
  return true
)

fn computePrimes(num: limit) -> PrimeStats (
  vars(
    num: count, sum, endExclusive
  )
  attribute:endExclusive = limit + 1
  for (n in 2..endExclusive) (
    if isPrime(n) then
      attribute:count = count + 1
      attribute:sum = sum + n
    end
  )
  return PrimeStats(count = count, sum = sum)
)

main(
  vars(
    PrimeStats: res
  )
  attribute:res = computePrimes(200000)
  console:printLine(res.count ' ' res.sum)
)

load:main()
```

---

## Análise técnica

- **Zero overhead sobre JavaScript puro:** `Trix (Bun)` (`257.19 ms`) empatou tecnicamente com `JavaScript (Bun)` (`249.81 ms`; nos primos: `20.15 ms` vs `20.14 ms`), e `Trix (Node.js)` (`363.08 ms`) ficou até ligeiramente à frente do `JavaScript (Node.js)` puro em `fib(38)` dentro da variação normal de warmup do V8.
- **Motivo do desempenho:** funções puras `fn` da Trix são compiladas diretamente para funções JS síncronas e monomórficas (`function _fn_nome(...)`), sem `async`/`await`, sem `_active`/`AbortController` no hot path e sem código de runtime ocioso graças ao **tree-shaking da `v1.3.0`** (que emite apenas `_console` leve para `console:printLine`, sem importar `node:readline`, `node:fs/promises` ou helpers não utilizados).
- **Build em milissegundos:** o compilador em Rust transpilou ambos os arquivos em **~2.2–5.3 ms** (vs `190 ms` do GCC, `317 ms` do `rustc`, `815 ms` do G++ e `2990 ms` do Go).
- **Posição no ecossistema:**
  - Atrás de compiladores nativos AOT (`C`, `C++`, `Rust`, `Go`) e `LuaJIT`, principalmente pelo uso de `number` (IEEE 754 `f64`) e pelo custo inicial do JIT do V8/JavaScriptCore.
  - Muito à frente de linguagens interpretadas clássicas: **~5×** sobre Lua `5.5`, **~12×–17×** sobre Python `3.14`, **~24×** sobre GNU Awk e **~30×–42×** sobre Perl `5.44`.
