# Benchmarks da Trix (`v1.6.0`)

Comparativo de desempenho de CPU medindo a **Trix (`v1.6.0`)** em dois runtimes (**Bun** e **Node.js**) contra 11 linguagens/runtimes populares executados localmente na mesma máquina.

> [!NOTE]
> Estes resultados representam **microbenchmarks sintéticos de CPU** (recursão e laços aritméticos) em uma máquina local. O desempenho real varia conforme o tipo de carga (I/O, memória, strings, concorrência), versão do runtime e hardware.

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
