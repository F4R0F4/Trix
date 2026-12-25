use trix::lexer::Lexer;
use trix::parser::parser::Parser;
use trix::semantic::{self, SemanticContext};

fn analyze_src(src: &str) -> Result<SemanticContext, Vec<trix::semantic::symbols::SemanticError>> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    let program = Parser::new(tokens).parse_program().expect("parser ok");
    semantic::analyze(&program)
}

#[test]
fn calc_example_passes_semantic_analysis() {
    let src = include_str!("../examples/calc.txr");
    let ctx = analyze_src(src).expect("calc.txr deve passar na análise semântica");
    assert!(ctx.symbols.vars.contains_key("v1"));
    assert!(ctx.symbols.vars.contains_key("result"));
    assert!(ctx.symbols.blocks.contains_key("main"));
    assert!(ctx.let_deps.contains_key("result"));
}

#[test]
fn rejects_duplicate_var_and_block() {
    let dup_var = "vars(\n  num: x\n  text: x\n)";
    assert!(analyze_src(dup_var).is_err());

    let dup_block = "main(\n  kill:main()\n)\nmain(\n  kill:main()\n)";
    assert!(analyze_src(dup_block).is_err());
}

#[test]
fn rejects_undeclared_var_and_block() {
    let undef_var = "main(\n  attribute:missing = 1\n)";
    assert!(analyze_src(undef_var).is_err());

    let undef_block = "load:missing()";
    assert!(analyze_src(undef_block).is_err());

    let undef_kill = "main(\n  kill:other()\n)";
    assert!(analyze_src(undef_kill).is_err());
}

#[test]
fn rejects_type_mismatches_without_implicit_conversion() {
    // Atribuição text -> num
    assert!(analyze_src("vars(\n  num: age\n)\nmain(\n  attribute:age = 'Arthur'\n)").is_err());

    // console:read (text) -> num
    assert!(
        analyze_src("vars(\n  num: age\n)\nmain(\n  attribute:age = console:read('? ')\n)")
            .is_err()
    );

    // Fórmula let incompatível
    assert!(
        analyze_src("vars(\n  num: a\n  bool: flag\n)\nmain(\n  let (a + 1 = flag)\n)").is_err()
    );

    // Aritmética com text
    assert!(
        analyze_src("vars(\n  num: a\n  text: s\n)\nmain(\n  attribute:a = a + s\n)").is_err()
    );

    // Unário '-' em bool
    assert!(
        analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = -b\n)").is_err()
    );

    // Condição do if não-booleana
    assert!(
        analyze_src("vars(\n  num: a\n)\nmain(\n  if a then kill:main()\n)").is_err()
    );

    // Comparação distribuída com tipos incompatíveis
    assert!(
        analyze_src("vars(\n  num: a\n  text: b\n)\nmain(\n  if a or b == 0 then kill:main()\n)")
            .is_err()
    );

    // Operador de ordem em texto
    assert!(
        analyze_src("vars(\n  text: a, b\n)\nmain(\n  if a or b < 'z' then kill:main()\n)")
            .is_err()
    );

    // Operador lógico com num
    assert!(
        analyze_src("vars(\n  num: a, b\n)\nmain(\n  if a and b then kill:main()\n)").is_err()
    );
}

#[test]
fn rejects_unknown_module_action_and_void_in_expr() {
    assert!(analyze_src("main(\n  unknown:do()\n)").is_err());
    assert!(analyze_src("main(\n  console:doesNotExist()\n)").is_err());
    assert!(
        analyze_src("vars(\n  text: t\n)\nmain(\n  attribute:t = console:printLine('hi')\n)")
            .is_err()
    );
}

#[test]
fn detects_let_dependency_cycles() {
    // Ciclo direto (self-cycle)
    let self_cycle = "vars(\n  num: a\n)\nmain(\n  let (a + 1 = a)\n)";
    let errs = analyze_src(self_cycle).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("Ciclo")));

    // Ciclo de 2 nós
    let two_cycle = "vars(\n  num: a, b\n)\nmain(\n  let (b + 1 = a)\n  let (a + 1 = b)\n)";
    let errs = analyze_src(two_cycle).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("Ciclo")));

    // Ciclo de 3 nós
    let three_cycle =
        "vars(\n  num: a, b, c\n)\nmain(\n  let (b + 1 = a)\n  let (c + 1 = b)\n  let (a + 1 = c)\n)";
    let errs = analyze_src(three_cycle).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("Ciclo")));
}

#[test]
fn accepts_valid_chained_let_formulas() {
    let src = r#"
vars(
  num: v1, v2, result, doubled
)
main(
  let (v1 / v2 = result)
  let (result * 2 = doubled)
)
"#;
    let ctx = analyze_src(src).expect("cadeia válida sem ciclo");
    assert!(ctx.let_deps["result"].contains("v1"));
    assert!(ctx.let_deps["result"].contains("v2"));
    assert!(ctx.let_deps["doubled"].contains("result"));
}

#[test]
fn rejects_attribute_on_let_target() {
    let src = "vars(\n  num: a, b\n)\nmain(\n  let (a + 1 = b)\n  attribute:b = 5\n)";
    let errs = analyze_src(src).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("attribute:b")));
}

#[test]
fn rejects_duplicate_let_formula() {
    let src = "vars(\n  num: a, b\n)\nmain(\n  let (a + 1 = b)\n  let (a * 2 = b)\n)";
    let errs = analyze_src(src).unwrap_err();
    assert!(errs
        .iter()
        .any(|e| e.message.contains("já possui uma fórmula 'let'")));
}

#[test]
fn rejects_let_inside_if_and_else() {
    let in_if =
        "vars(\n  num: a, b\n  bool: flag\n)\nmain(\n  if flag == true then\n    let (a + 1 = b)\n  end\n)";
    let errs_if = analyze_src(in_if).unwrap_err();
    assert!(errs_if
        .iter()
        .any(|e| e.message.contains("dentro de 'if'/'else'")));

    let in_else = "vars(\n  num: a, b\n  bool: flag\n)\nmain(\n  if flag == true then\n    attribute:a = 1\n  else\n    let (a + 1 = b)\n  end\n)";
    let errs_else = analyze_src(in_else).unwrap_err();
    assert!(errs_else
        .iter()
        .any(|e| e.message.contains("dentro de 'if'/'else'")));
}

#[test]
fn accepts_valid_not_and_mod() {
    let src = r#"
vars(
  num: a, b, rem
  bool: flag, inv, dbl, isZeroNeg
)
main(
  let (a % b = rem)
  attribute:inv = not flag
  attribute:dbl = not not flag
  attribute:isZeroNeg = not a == 0
  if not flag and a % 2 == 0 then
    console:printLine(rem)
  end
)
"#;
    assert!(analyze_src(src).is_ok());
}

#[test]
fn rejects_invalid_not_and_mod_types() {
    assert!(analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = not 0\n)").is_err());
    assert!(analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = not 'a'\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = 'a' % 2\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = 2 % 'a'\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = true % 2\n)").is_err());
}

#[test]
fn accepts_valid_loops_and_flow_control() {
    let src = r#"
vars(
  num: n, acc
)
main(
  while (n < 5) (
    attribute:n = n + 1
    if n == 2 then continue
    if n == 4 then break
  )
  for (i in 0..4) (
    for (j in 0..2) (
      if i and j == 1 then continue
      attribute:acc = acc + i + j
    )
  )
)
"#;
    assert!(analyze_src(src).is_ok());
}

#[test]
fn rejects_break_and_continue_outside_loop() {
    assert!(analyze_src("main(\n  break\n)").is_err());
    assert!(analyze_src("main(\n  continue\n)").is_err());
    assert!(analyze_src("vars(\n  bool: f\n)\nmain(\n  if f == true then break\n)").is_err());
}

#[test]
fn rejects_invalid_while_and_for_types() {
    // while não-booleano
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  while (n) (\n    break\n  )\n)").is_err());
    // limites de for não-numéricos
    assert!(analyze_src("main(\n  for (i in 'a'..10) (\n    console:printLine(i)\n  )\n)").is_err());
    assert!(analyze_src("main(\n  for (i in 0..true) (\n    console:printLine(i)\n  )\n)").is_err());
}

#[test]
fn rejects_let_inside_loops() {
    let in_while = "vars(\n  num: a, b\n)\nmain(\n  while (a < 3) (\n    let (a + 1 = b)\n  )\n)";
    assert!(analyze_src(in_while).is_err());

    let in_for = "vars(\n  num: a, b\n)\nmain(\n  for (i in 0..3) (\n    let (a + 1 = b)\n  )\n)";
    assert!(analyze_src(in_for).is_err());
}

#[test]
fn rejects_for_var_mutation_shadowing_and_self_bound() {
    // Escrita na variável de iteração
    let mutate = "main(\n  for (i in 0..3) (\n    attribute:i = 1\n  )\n)";
    let errs_mut = analyze_src(mutate).unwrap_err();
    assert!(errs_mut
        .iter()
        .any(|e| e.message.contains("somente-leitura")));

    // Shadowing de variável global
    let shadow_global = "vars(\n  num: i\n)\nmain(\n  for (i in 0..3) (\n    console:printLine(i)\n  )\n)";
    assert!(analyze_src(shadow_global).is_err());

    // Shadowing de loop externo
    let shadow_outer =
        "main(\n  for (i in 0..3) (\n    for (i in 0..2) (\n      console:printLine(i)\n    )\n  )\n)";
    assert!(analyze_src(shadow_outer).is_err());

    // Auto-referência no limite (fora de escopo)
    let self_bound = "main(\n  for (i in i..10) (\n    console:printLine(i)\n  )\n)";
    assert!(analyze_src(self_bound).is_err());
}

#[test]
fn accepts_valid_block_params_local_vars_and_multiple_loads() {
    let src = r#"
vars(
  num: total
)
greet(text: name, num: times)(
  vars(
    num: count
    text: prefix
  )
  attribute:prefix = 'Hi '
  for (i in 0..times) (
    attribute:count = count + 1
    attribute:total = total + 1
    console:printLine(prefix name ' #' count ' (' i ')')
  )
)
main(
  load:greet('Ana', 2)
  load:greet('Beto', 3)
)
load:main()
"#;
    let ctx = analyze_src(src).expect("bloco parametrizado com vars local e for deve ser válido");
    assert_eq!(ctx.symbols.blocks["greet"].len(), 2);
    assert!(ctx.symbols.blocks["main"].is_empty());
}

#[test]
fn rejects_invalid_load_arity_and_arg_types() {
    // Aridade errada (poucos argumentos)
    let too_few = "greet(text: name, num: times)(\n  console:printLine(name)\n)\nmain(\n  load:greet('Ana')\n)";
    assert!(analyze_src(too_few).is_err());

    // Aridade errada (argumentos demais)
    let too_many = "greet(text: name)(\n  console:printLine(name)\n)\nmain(\n  load:greet('Ana', 2)\n)";
    assert!(analyze_src(too_many).is_err());

    // Bloco sem parâmetros chamado com argumento
    let unexpected_arg = "helper(\n  console:printLine('ok')\n)\nmain(\n  load:helper(1)\n)";
    assert!(analyze_src(unexpected_arg).is_err());

    // Tipo de argumento errado (num em vez de text)
    let wrong_type_1 = "greet(text: name, num: times)(\n  console:printLine(name)\n)\nmain(\n  load:greet(123, 2)\n)";
    assert!(analyze_src(wrong_type_1).is_err());

    // Tipo de argumento errado (bool em vez de num)
    let wrong_type_2 = "greet(text: name, num: times)(\n  console:printLine(name)\n)\nmain(\n  load:greet('Ana', true)\n)";
    assert!(analyze_src(wrong_type_2).is_err());
}

#[test]
fn rejects_param_and_local_shadowing_or_duplicates() {
    // Parâmetro fazendo shadowing de variável global
    let shadow_param = "vars(\n  num: x\n)\nhelper(num: x)(\n  console:printLine(x)\n)";
    assert!(analyze_src(shadow_param).is_err());

    // Local fazendo shadowing de variável global
    let shadow_local = "vars(\n  num: x\n)\nhelper(\n  vars(\n    num: x\n  )\n  console:printLine(x)\n)";
    assert!(analyze_src(shadow_local).is_err());

    // Parâmetros duplicados
    let dup_param = "helper(num: x, text: x)(\n  console:printLine(x)\n)";
    assert!(analyze_src(dup_param).is_err());

    // Locais duplicados
    let dup_local = "helper(\n  vars(\n    num: c\n    text: c\n  )\n)";
    assert!(analyze_src(dup_local).is_err());

    // Local com mesmo nome de parâmetro
    let local_collides_param = "helper(num: x)(\n  vars(\n    num: x\n  )\n)";
    assert!(analyze_src(local_collides_param).is_err());
}

#[test]
fn rejects_attribute_on_readonly_param() {
    let src = "greet(num: times)(\n  attribute:times = 5\n)";
    let errs = analyze_src(src).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("somente-leitura")));
}

#[test]
fn rejects_let_with_local_or_param_as_target_or_in_expr() {
    // Parâmetro como destino de let
    let param_target = "vars(\n  num: a\n)\nhelper(num: p)(\n  let (a + 1 = p)\n)";
    assert!(analyze_src(param_target).is_err());

    // Local como destino de let
    let local_target = "vars(\n  num: a\n)\nhelper(\n  vars(\n    num: loc\n  )\n  let (a + 1 = loc)\n)";
    assert!(analyze_src(local_target).is_err());

    // Parâmetro na expressão de let
    let param_in_expr = "vars(\n  num: res\n)\nhelper(num: p)(\n  let (p + 1 = res)\n)";
    assert!(analyze_src(param_in_expr).is_err());

    // Local na expressão de let
    let local_in_expr = "vars(\n  num: res\n)\nhelper(\n  vars(\n    num: loc\n  )\n  let (loc * 2 = res)\n)";
    assert!(analyze_src(local_in_expr).is_err());
}

#[test]
fn rejects_local_vars_in_nested_scopes_and_for_collisions() {
    // vars local dentro de if
    let in_if = "vars(\n  bool: flag\n)\nmain(\n  if flag == true then\n    vars(\n      num: x\n    )\n  end\n)";
    assert!(analyze_src(in_if).is_err());

    // vars local dentro de while
    let in_while = "vars(\n  bool: flag\n)\nmain(\n  while (flag) (\n    vars(\n      num: x\n    )\n    break\n  )\n)";
    assert!(analyze_src(in_while).is_err());

    // vars local dentro de for
    let in_for = "main(\n  for (i in 0..3) (\n    vars(\n      num: x\n    )\n  )\n)";
    assert!(analyze_src(in_for).is_err());

    // for colidindo com parâmetro
    let for_param = "helper(num: i)(\n  for (i in 0..3) (\n    console:printLine(i)\n  )\n)";
    assert!(analyze_src(for_param).is_err());

    // for colidindo com variável local
    let for_local = "helper(\n  vars(\n    num: i\n  )\n  for (i in 0..3) (\n    console:printLine(i)\n  )\n)";
    assert!(analyze_src(for_local).is_err());
}

#[test]
fn accepts_valid_pure_and_recursive_fns() {
    let src = r#"
fn answer() -> num (
  return 42
)

fn add(num: a, num: b) -> num (
  vars(
    num: tmp
  )
  attribute:tmp = a + b
  return tmp
)

fn factorial(num: n) -> num (
  if n <= 1 then return 1
  return n * factorial(n - 1)
)

fn isEven(num: n) -> bool (
  if n == 0 then
    return true
  else
    return isOdd(n - 1)
  end
)

fn isOdd(num: n) -> bool (
  if n == 0 then
    return false
  else
    return isEven(n - 1)
  end
)

vars(
  num: v1, v2, sum, f5, ans
  bool: ev
)

main(
  let (add(v1, v2) = sum)
  attribute:v1 = 10
  attribute:v2 = 5
  attribute:ans = answer()
  attribute:f5 = factorial(5)
  attribute:ev = isEven(4)
  console:printLine('sum=' sum ', ans=' ans ', 5!=' f5 ', even=' ev)
)

load:main()
"#;
    let ctx = analyze_src(src).expect("funções puras, recursivas e uso em let devem ser válidos");
    assert_eq!(ctx.symbols.functions.len(), 5);
    assert!(ctx.let_deps["sum"].contains("v1"));
    assert!(ctx.let_deps["sum"].contains("v2"));
}

#[test]
fn detects_let_cycle_through_fn_call() {
    // Ciclo direto via chamada de fn
    let direct_cycle = r#"
fn add(num: a, num: b) -> num (
  return a + b
)
vars(
  num: sum
)
main(
  let (add(sum, 1) = sum)
)
"#;
    let errs = analyze_src(direct_cycle).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("Ciclo")));

    // Ciclo indireto de 2 nós passando por fn
    let indirect_cycle = r#"
fn inc(num: x) -> num (
  return x + 1
)
vars(
  num: a, b
)
main(
  let (inc(b) = a)
  let (inc(a) = b)
)
"#;
    let errs2 = analyze_src(indirect_cycle).unwrap_err();
    assert!(errs2.iter().any(|e| e.message.contains("Ciclo")));
}

#[test]
fn rejects_fn_missing_definite_return() {
    // fn vazia
    let empty_fn = "fn empty() -> num (\n)";
    assert!(analyze_src(empty_fn).is_err());

    // if sem else retornando apenas no then
    let if_no_else = r#"
fn maybe(num: n) -> num (
  if n > 0 then
    return 1
  end
)
"#;
    assert!(analyze_src(if_no_else).is_err());

    // if sem else seguido de loop (while/for não garantem execução)
    let if_then_loop = r#"
fn loopReturn(num: n) -> num (
  if n > 0 then return 1
  for (i in 0..n) (
    return i
  )
)
"#;
    assert!(analyze_src(if_then_loop).is_err());

    // if/else onde apenas um ramo retorna
    let half_if_else = r#"
fn half(num: n) -> num (
  if n > 0 then
    return 1
  else
    vars(
      num: x
    )
  end
)
"#;
    assert!(analyze_src(half_if_else).is_err());
}

#[test]
fn rejects_impure_fn_operations() {
    // Leitura de variável global
    let read_global = r#"
vars(
  num: g
)
fn badRead() -> num (
  return g
)
"#;
    assert!(analyze_src(read_global).is_err());

    // Escrita em variável global
    let write_global = r#"
vars(
  num: g
)
fn badWrite() -> num (
  attribute:g = 10
  return 1
)
"#;
    assert!(analyze_src(write_global).is_err());

    // Chamada console:printLine
    let console_print = r#"
fn badPrint(num: n) -> num (
  console:printLine(n)
  return n
)
"#;
    assert!(analyze_src(console_print).is_err());

    // Chamada console:readNum em expressão
    let console_read = r#"
fn badReadConsole() -> num (
  return console:readNum('? ')
)
"#;
    assert!(analyze_src(console_read).is_err());

    // load: dentro de fn
    let load_in_fn = r#"
helper(
  console:printLine('hi')
)
fn badLoad() -> num (
  load:helper()
  return 1
)
"#;
    assert!(analyze_src(load_in_fn).is_err());

    // kill: dentro de fn
    let kill_in_fn = r#"
helper(
  console:printLine('hi')
)
fn badKill() -> num (
  kill:helper()
  return 1
)
"#;
    assert!(analyze_src(kill_in_fn).is_err());

    // let dentro de fn
    let let_in_fn = r#"
vars(
  num: a, b
)
fn badLet() -> num (
  let (a + 1 = b)
  return 1
)
"#;
    assert!(analyze_src(let_in_fn).is_err());
}

#[test]
fn rejects_invalid_fn_calls_and_return_outside_fn() {
    // Aridade errada
    let wrong_arity = r#"
fn add(num: a, num: b) -> num (
  return a + b
)
vars(
  num: r
)
main(
  attribute:r = add(1)
)
"#;
    assert!(analyze_src(wrong_arity).is_err());

    // Tipo de argumento errado
    let wrong_arg_type = r#"
fn add(num: a, num: b) -> num (
  return a + b
)
vars(
  num: r
)
main(
  attribute:r = add(1, '2')
)
"#;
    assert!(analyze_src(wrong_arg_type).is_err());

    // Tipo de retorno errado
    let wrong_return_type = r#"
fn badRet() -> num (
  return 'texto'
)
"#;
    assert!(analyze_src(wrong_return_type).is_err());

    // return fora de fn (dentro de bloco)
    let return_in_block = r#"
main(
  return 1
)
"#;
    assert!(analyze_src(return_in_block).is_err());

    // Chamada de função inexistente
    let unknown_fn = r#"
vars(
  num: r
)
main(
  attribute:r = nope(1)
)
"#;
    assert!(analyze_src(unknown_fn).is_err());

    // Colisão de nome: fn vs block
    let fn_vs_block = r#"
fn dup() -> num (
  return 1
)
dup(
  console:printLine('hi')
)
"#;
    assert!(analyze_src(fn_vs_block).is_err());

    // Colisão de nome: fn vs global var
    let fn_vs_var = r#"
vars(
  num: dup
)
fn dup() -> num (
  return 1
)
"#;
    assert!(analyze_src(fn_vs_var).is_err());

    // Funções duplicadas
    let dup_fn = r#"
fn dup() -> num (
  return 1
)
fn dup() -> num (
  return 2
)
"#;
    assert!(analyze_src(dup_fn).is_err());

    // Mutação de parâmetro em fn
    let mutate_param = r#"
fn badMut(num: x) -> num (
  attribute:x = 2
  return x
)
"#;
    assert!(analyze_src(mutate_param).is_err());
}

#[test]
fn accepts_valid_lists_module_for_in_fn_and_let() {
    let src = r#"
fn emptyNums() -> list<num> (
  return []
)

fn sumList(list<num>: xs) -> num (
  vars(
    num: acc
  )
  for (x in xs) (
    attribute:acc = acc + x
  )
  return acc
)

fn buildDoubled(list<num>: xs) -> list<num> (
  vars(
    list<num>: out
  )
  attribute:out = []
  for (x in xs) (
    list:push(out, x * 2)
  )
  attribute:out[0] = 99
  return out
)

vars(
  list<num>: scores, extra, merged, sub, emptyRes
  list<text>: names
  list<bool>: flags
  num: first, popped, total, count
)

main(
  let (list:len(scores) = count)
  let (sumList(scores) = total)

  attribute:scores = []
  attribute:scores = [10, 20, 30]
  attribute:names = ['Ana', 'Beto']
  attribute:flags = [true, false]

  attribute:first = scores[0]
  attribute:scores[0] = 99
  list:push(scores, 40)
  attribute:popped = list:pop(scores)

  attribute:extra = list:concat(scores, [])
  attribute:merged = list:concat(scores, extra)
  attribute:sub = list:slice(merged, 0, 2)
  attribute:emptyRes = emptyNums()
  attribute:extra = buildDoubled([])

  for (s in scores) (
    console:printLine(s)
  )

  list:clear(extra)
  console:printLine('count=' count ', total=' total ', first=' first ', popped=' popped)
)

load:main()
"#;
    let ctx = analyze_src(src).expect("operações válidas de list<T> v0.4 devem passar");
    assert!(ctx.let_deps["count"].contains("scores"));
    assert!(ctx.let_deps["total"].contains("scores"));
}

#[test]
fn rejects_invalid_list_literals_and_indexing() {
    // [] sem contexto tipado
    let empty_no_ctx_for = "main(\n  for (x in []) (\n    console:printLine(x)\n  )\n)";
    assert!(analyze_src(empty_no_ctx_for).is_err());

    let empty_no_ctx_len = "vars(\n  num: n\n)\nmain(\n  attribute:n = list:len([])\n)";
    assert!(analyze_src(empty_no_ctx_len).is_err());

    let empty_no_ctx_print = "main(\n  console:printLine([])\n)";
    assert!(analyze_src(empty_no_ctx_print).is_err());

    // Literal misto [1, 'a']
    let mixed = "vars(\n  list<num>: xs\n)\nmain(\n  attribute:xs = [1, 'a']\n)";
    assert!(analyze_src(mixed).is_err());

    // Índice não-num na leitura
    let bad_read_idx = "vars(\n  list<num>: scores\n  num: x\n)\nmain(\n  attribute:x = scores['a']\n)";
    assert!(analyze_src(bad_read_idx).is_err());

    // Índice não-num na escrita
    let bad_write_idx = "vars(\n  list<num>: scores\n)\nmain(\n  attribute:scores[true] = 99\n)";
    assert!(analyze_src(bad_write_idx).is_err());

    // Valor de tipo errado na escrita por índice
    let bad_write_val = "vars(\n  list<num>: scores\n)\nmain(\n  attribute:scores[0] = 'nope'\n)";
    assert!(analyze_src(bad_write_val).is_err());
}

#[test]
fn rejects_illegal_list_mutations_and_void_list_calls_in_expr() {
    // list:push em parâmetro de fn
    let push_fn_param = r#"
fn badPush(list<num>: xs) -> num (
  list:push(xs, 1)
  return 0
)
"#;
    assert!(analyze_src(push_fn_param).is_err());

    // list:pop em parâmetro de fn
    let pop_fn_param = r#"
fn badPop(list<num>: xs) -> num (
  return list:pop(xs)
)
"#;
    assert!(analyze_src(pop_fn_param).is_err());

    // list:clear em parâmetro de fn
    let clear_fn_param = r#"
fn badClear(list<num>: xs) -> num (
  list:clear(xs)
  return 0
)
"#;
    assert!(analyze_src(clear_fn_param).is_err());

    // attribute:xs[0] = ... em parâmetro de fn
    let index_fn_param = r#"
fn badIdx(list<num>: xs) -> num (
  attribute:xs[0] = 42
  return 0
)
"#;
    assert!(analyze_src(index_fn_param).is_err());

    // Mutação de parâmetro de bloco
    let push_block_param = r#"
worker(list<num>: xs)(
  list:push(xs, 1)
)
"#;
    assert!(analyze_src(push_block_param).is_err());

    let index_block_param = r#"
worker(list<num>: xs)(
  attribute:xs[0] = 1
)
"#;
    assert!(analyze_src(index_block_param).is_err());

    // Mutação de lista global dentro de fn
    let mutate_global_in_fn = r#"
vars(
  list<num>: scores
)
fn badGlobal() -> num (
  list:push(scores, 1)
  return 0
)
"#;
    assert!(analyze_src(mutate_global_in_fn).is_err());

    let index_global_in_fn = r#"
vars(
  list<num>: scores
)
fn badGlobalIdx() -> num (
  attribute:scores[0] = 1
  return 0
)
"#;
    assert!(analyze_src(index_global_in_fn).is_err());

    // list:push e list:clear em posição de expressão
    let push_in_expr = r#"
vars(
  list<num>: scores
  num: r
)
main(
  attribute:r = list:push(scores, 1)
)
"#;
    assert!(analyze_src(push_in_expr).is_err());

    let clear_in_expr = r#"
vars(
  list<num>: scores
  num: r
)
main(
  attribute:r = list:clear(scores)
)
"#;
    assert!(analyze_src(clear_in_expr).is_err());
}

#[test]
fn rejects_list_concat_mismatch_for_in_non_list_and_let_cycles() {
    // list:concat com tipos diferentes
    let concat_mismatch = r#"
vars(
  list<num>: nums
  list<text>: texts
  list<num>: out
)
main(
  attribute:out = list:concat(nums, texts)
)
"#;
    assert!(analyze_src(concat_mismatch).is_err());

    // for (x in numVar)
    let for_non_list = r#"
vars(
  num: numVar
)
main(
  for (x in numVar) (
    console:printLine(x)
  )
)
"#;
    assert!(analyze_src(for_non_list).is_err());

    // Ciclo em let via list:len
    let cycle_len = r#"
vars(
  list<num>: scores
  num: n
)
main(
  let ([n] = scores)
  let (list:len(scores) = n)
)
"#;
    let errs_len = analyze_src(cycle_len).unwrap_err();
    assert!(errs_len.iter().any(|e| e.message.contains("Ciclo")));

    // Ciclo em let via fn com lista
    let cycle_fn = r#"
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
  let ([total] = scores)
  let (sumList(scores) = total)
)
"#;
    let errs_fn = analyze_src(cycle_fn).unwrap_err();
    assert!(errs_fn.iter().any(|e| e.message.contains("Ciclo")));
}

#[test]
fn accepts_valid_structs_nested_lists_fn_and_let() {
    let src = r#"
struct Address(
  text: city
  num: zip
)

struct User(
  text: name
  num: age
  bool: active
  list<text>: tags
  Address: addr
)

fn makeUser(text: name, num: age, text: city) -> User (
  vars(
    User: local
  )
  attribute:local = User()
  attribute:local.name = name
  attribute:local.age = age
  attribute:local.active = true
  attribute:local.tags = ['member']
  attribute:local.addr = Address(zip = 12345, city = city)
  return local
)

fn sumAges(list<User>: xs) -> num (
  vars(
    num: acc
  )
  for (u in xs) (
    attribute:acc = acc + u.age
  )
  return acc
)

fn isAdult(User: u) -> bool (
  return u.age >= 18
)

vars(
  User: user, emptyUser
  list<User>: users
  num: nextAge, totalAges
  bool: adult
)

showUser(User: u)(
  console:printLine('User: ' (u.name) ' from ' (u.addr.city))
)

main(
  let (user.age + 1 = nextAge)
  let (isAdult(user) = adult)
  let (sumAges(users) = totalAges)

  attribute:emptyUser = User()
  attribute:user = User(active = true, age = 25, name = 'Ana', tags = [], addr = Address(city = 'SP', zip = 1000))
  attribute:user.age = 18
  attribute:users = [user, makeUser('Beto', 30, 'RJ')]
  attribute:users[0].age = 20

  for (u in users) (
    console:printLine(u.name)
  )

  load:showUser(user)
  console:printLine('nextAge=' nextAge ', adult=' adult ', totalAges=' totalAges)
)

load:main()
"#;
    let ctx = analyze_src(src).expect("structs v0.5 válidas devem passar na análise semântica");
    assert!(ctx.symbols.structs.contains_key("Address"));
    assert!(ctx.symbols.structs.contains_key("User"));
    assert!(ctx.let_deps["nextAge"].contains("user"));
    assert!(ctx.let_deps["adult"].contains("user"));
    assert!(ctx.let_deps["totalAges"].contains("users"));
}

#[test]
fn rejects_struct_cycles_duplicates_and_name_collisions() {
    // Ciclo direto Node -> Node
    let self_cycle = r#"
struct Node(
  num: value
  Node: next
)
"#;
    let errs_self = analyze_src(self_cycle).unwrap_err();
    assert!(errs_self.iter().any(|e| e.message.contains("Ciclo")));

    // Ciclo indireto A -> B -> A
    let indirect_cycle = r#"
struct A(
  B: b
)
struct B(
  A: a
)
"#;
    let errs_ind = analyze_src(indirect_cycle).unwrap_err();
    assert!(errs_ind.iter().any(|e| e.message.contains("Ciclo")));

    // Struct duplicada
    let dup_struct = r#"
struct User(
  text: name
)
struct User(
  num: age
)
"#;
    assert!(analyze_src(dup_struct).is_err());

    // Campo duplicado na mesma struct
    let dup_field = r#"
struct User(
  text: name
  num: name
)
"#;
    assert!(analyze_src(dup_field).is_err());

    // Colisão struct vs vars
    let vs_var = r#"
struct User(
  text: name
)
vars(
  num: User
)
"#;
    assert!(analyze_src(vs_var).is_err());

    // Colisão struct vs block
    let vs_block = r#"
struct User(
  text: name
)
User(
  console:printLine('hi')
)
"#;
    assert!(analyze_src(vs_block).is_err());

    // Colisão struct vs fn
    let vs_fn = r#"
struct User(
  text: name
)
fn User() -> num (
  return 1
)
"#;
    assert!(analyze_src(vs_fn).is_err());
}

#[test]
fn rejects_invalid_struct_literals() {
    // Campo faltando
    let missing_field = r#"
struct User(
  text: name
  num: age
)
vars(
  User: u
)
main(
  attribute:u = User(name = 'Ana')
)
"#;
    assert!(analyze_src(missing_field).is_err());

    // Campo desconhecido
    let unknown_field = r#"
struct User(
  text: name
  num: age
)
vars(
  User: u
)
main(
  attribute:u = User(name = 'Ana', age = 25, extra = true)
)
"#;
    assert!(analyze_src(unknown_field).is_err());

    // Campo duplicado no literal
    let dup_lit_field = r#"
struct User(
  text: name
  num: age
)
vars(
  User: u
)
main(
  attribute:u = User(name = 'Ana', name = 'Beto', age = 25)
)
"#;
    assert!(analyze_src(dup_lit_field).is_err());

    // Tipo errado no literal
    let wrong_field_type = r#"
struct User(
  text: name
  num: age
)
vars(
  User: u
)
main(
  attribute:u = User(name = 'Ana', age = 'vinte')
)
"#;
    assert!(analyze_src(wrong_field_type).is_err());
}

#[test]
fn rejects_illegal_struct_field_mutations_and_let_cycles() {
    // attribute:u.age = 18 em parâmetro de fn
    let mutate_fn_param = r#"
struct User(
  num: age
)
fn bad(User: u) -> num (
  attribute:u.age = 18
  return u.age
)
"#;
    assert!(analyze_src(mutate_fn_param).is_err());

    // attribute:u.age = 18 em parâmetro de bloco
    let mutate_block_param = r#"
struct User(
  num: age
)
worker(User: u)(
  attribute:u.age = 18
)
"#;
    assert!(analyze_src(mutate_block_param).is_err());

    // attribute:u.age = 18 em variável de for
    let mutate_for_var = r#"
struct User(
  num: age
)
vars(
  list<User>: users
)
main(
  for (u in users) (
    attribute:u.age = 18
  )
)
"#;
    assert!(analyze_src(mutate_for_var).is_err());

    // attribute:u.age = 18 em global dentro de fn
    let mutate_global_in_fn = r#"
struct User(
  num: age
)
vars(
  User: u
)
fn badGlobal() -> num (
  attribute:u.age = 18
  return 0
)
"#;
    assert!(analyze_src(mutate_global_in_fn).is_err());

    // Ciclo em let via campo de struct: let (u.age + 1 = x) e let (makeUser(x) = u)
    let let_cycle_struct = r#"
struct User(
  num: age
)
fn makeUser(num: a) -> User (
  return User(age = a)
)
vars(
  User: u
  num: x
)
main(
  let (u.age + 1 = x)
  let (makeUser(x) = u)
)
"#;
    let errs = analyze_src(let_cycle_struct).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("Ciclo")));
}

#[test]
fn accepts_valid_v06_stdlib_and_mutable_list_paths() {
    let src = r#"
struct Profile(
  list<text>: tags
)

struct User(
  text: name
  num: score
  Profile: profile
)

fn normalize(text: raw) -> text (
  return text:upper(text:trim(raw))
)

fn hypotSq(num: x, num: y) -> num (
  return math:pow(math:abs(x), 2) + math:pow(math:abs(y), 2)
)

fn parseCount(text: raw) -> num (
  return json:parse(raw)
)

fn firstTagLen(User: u) -> num (
  return text:len(text:join(u.profile.tags, ','))
)

vars(
  User: user, parsedUser
  num: a, b, dist, nVal, parsedNum, textLen, rounded, fnCount, tagLen
  text: s, up, low, rep, joined, rawScalar, rawList, rawUser, fileData, poppedTag
  bool: hasSub, existsFlag
  list<text>: parts
  list<num>: nums
)

main(
  let (math:sqrt(math:pow(a, 2) + math:pow(b, 2)) = dist)
  let (text:len(s) = textLen)
  let (json:parse(rawScalar) = nVal)

  attribute:a = math:min(math:max(3, 4), math:ceil(2.1))
  attribute:b = math:floor(4.9)
  attribute:rounded = math:round(3.6)

  attribute:s = normalize('  hello,trix  ')
  attribute:up = text:upper(s)
  attribute:low = text:lower(s)
  attribute:hasSub = text:contains(s, 'TRIX')
  attribute:rep = text:replace(s, 'HELLO', 'HI')
  attribute:parts = text:split(rep, ',')
  attribute:joined = text:join(parts, '-')

  attribute:user = User(name = 'Ana', score = hypotSq(3, 4), profile = Profile(tags = ['core']))
  list:push(user.profile.tags, 'v06')
  attribute:poppedTag = list:pop(user.profile.tags)
  list:push(user.profile.tags, poppedTag)
  list:clear(user.profile.tags)
  list:push(user.profile.tags, 'final')

  attribute:rawScalar = json:stringify(42)
  attribute:rawList = json:stringify([1, 2, 3])
  attribute:rawUser = json:stringify(user)

  attribute:parsedNum = json:parse(rawScalar)
  attribute:nums = json:parse(rawList)
  attribute:parsedUser = json:parse(rawUser)
  attribute:fnCount = parseCount(rawScalar)
  attribute:tagLen = firstTagLen(json:parse(rawUser))

  file:write('/tmp/trix_sem_test.json', rawUser)
  file:append('/tmp/trix_sem_test.json', '\n')
  attribute:existsFlag = file:exists('/tmp/trix_sem_test.json')
  attribute:fileData = file:read('/tmp/trix_sem_test.json')
)

load:main()
"#;
    let ctx = analyze_src(src).expect("stdlib v0.6 e caminhos mutáveis list: devem ser válidos");
    assert!(ctx.let_deps["dist"].contains("a"));
    assert!(ctx.let_deps["dist"].contains("b"));
    assert!(ctx.let_deps["textLen"].contains("s"));
    assert!(ctx.let_deps["nVal"].contains("rawScalar"));
    assert_eq!(ctx.json_parse_types.len(), 6);
}

#[test]
fn rejects_json_parse_without_expected_type() {
    // Em console:printLine sem contexto tipado
    assert!(analyze_src("main(\n  console:printLine(json:parse('123'))\n)").is_err());

    // Em json:stringify sem contexto tipado
    assert!(analyze_src(
        "vars(\n  text: out\n)\nmain(\n  attribute:out = json:stringify(json:parse('123'))\n)"
    )
    .is_err());

    // Em statement solto
    assert!(analyze_src("main(\n  json:parse('123')\n)").is_err());
}

#[test]
fn rejects_impure_file_and_console_in_fn_and_let() {
    // file:* dentro de fn
    let file_read_fn = "fn bad() -> text (\n  return file:read('/tmp/a')\n)";
    assert!(analyze_src(file_read_fn).is_err());

    let file_write_fn = "fn bad() -> num (\n  file:write('/tmp/a', 'x')\n  return 0\n)";
    assert!(analyze_src(file_write_fn).is_err());

    let file_exists_fn = "fn bad() -> bool (\n  return file:exists('/tmp/a')\n)";
    assert!(analyze_src(file_exists_fn).is_err());

    // file:* dentro de let
    let file_in_let = "vars(\n  text: out\n)\nmain(\n  let (file:read('/tmp/a') = out)\n)";
    assert!(analyze_src(file_in_let).is_err());

    let file_exists_let = "vars(\n  bool: ok\n)\nmain(\n  let (file:exists('/tmp/a') = ok)\n)";
    assert!(analyze_src(file_exists_let).is_err());

    // console:* dentro de fn (extra check) e dentro de let
    let console_in_fn = "fn bad() -> text (\n  return console:read('? ')\n)";
    assert!(analyze_src(console_in_fn).is_err());

    let console_in_let = "vars(\n  text: out\n)\nmain(\n  let (console:read('? ') = out)\n)";
    assert!(analyze_src(console_in_let).is_err());

    let console_num_let = "vars(\n  num: n\n)\nmain(\n  let (console:readNum('? ') = n)\n)";
    assert!(analyze_src(console_num_let).is_err());
}

#[test]
fn rejects_file_void_in_expr_and_invalid_stdlib_types_or_arity() {
    // file:write e file:append em posição de expressão
    assert!(analyze_src(
        "vars(\n  text: t\n)\nmain(\n  attribute:t = file:write('/tmp/a', 'x')\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: t\n)\nmain(\n  attribute:t = file:append('/tmp/a', 'x')\n)"
    )
    .is_err());

    // math: tipos e aridade errados
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = math:abs('1')\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = math:pow(2)\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = math:min(1, '2')\n)").is_err());

    // text: tipos e aridade errados
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = text:len(123)\n)").is_err());
    assert!(analyze_src("vars(\n  text: t\n)\nmain(\n  attribute:t = text:replace('a', 'b')\n)").is_err());
    assert!(analyze_src("vars(\n  text: t\n)\nmain(\n  attribute:t = text:join([1, 2], ',')\n)").is_err());

    // json: tipos e aridade errados
    assert!(analyze_src("vars(\n  text: t\n)\nmain(\n  attribute:t = json:stringify(1, 2)\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = json:parse(123)\n)").is_err());
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = json:parse('1', '2')\n)").is_err());

    // file: tipos e aridade errados
    assert!(analyze_src("vars(\n  text: t\n)\nmain(\n  attribute:t = file:read(123)\n)").is_err());
    assert!(analyze_src("main(\n  file:write('/tmp/a', 123)\n)").is_err());
    assert!(analyze_src("vars(\n  bool: b\n)\nmain(\n  attribute:b = file:exists()\n)").is_err());
}

#[test]
fn rejects_list_mutation_on_readonly_param_and_global_struct_paths() {
    // list:push(param.tags, 'x') em parâmetro de fn
    let push_fn_param_path = r#"
struct User(
  list<text>: tags
)
fn badPush(User: param) -> num (
  list:push(param.tags, 'x')
  return 0
)
"#;
    assert!(analyze_src(push_fn_param_path).is_err());

    // list:push(param.tags, 'x') em parâmetro de bloco
    let push_block_param_path = r#"
struct User(
  list<text>: tags
)
worker(User: param)(
  list:push(param.tags, 'x')
)
"#;
    assert!(analyze_src(push_block_param_path).is_err());

    // list:push(global.tags, 'x') dentro de fn
    let push_global_path_in_fn = r#"
struct User(
  list<text>: tags
)
vars(
  User: global
)
fn badGlobalPush() -> num (
  list:push(global.tags, 'x')
  return 0
)
"#;
    assert!(analyze_src(push_global_path_in_fn).is_err());
}

#[test]
fn accepts_valid_try_catch_throw_and_definite_return() {
    let src = r#"
fn requirePositive(num: x) -> num (
  if x <= 0 then
    throw 'neg'
  else
    return x
  end
)

fn safePositive(num: x) -> num (
  try (
    return requirePositive(x)
  ) catch (err) (
    return text:len(err)
  )
)

vars(
  num: res
)

main(
  try (
    attribute:res = safePositive(-3)
    if res < 0 then throw 'impossivel'
  ) catch (err) (
    console:printLine('erro: ' err)
  )
)

load:main()
"#;
    analyze_src(src).expect("try/catch/throw válidos em blocos e fn pura devem passar");
}

#[test]
fn rejects_invalid_try_catch_and_throw() {
    // throw com tipo não-text
    assert!(analyze_src("main(\n  throw 42\n)").is_err());
    assert!(analyze_src("fn bad() -> num (\n  throw true\n)").is_err());

    // attribute:err = ... (variável de catch é somente-leitura)
    let mutate_err = r#"
main(
  try (
    throw 'boom'
  ) catch (err) (
    attribute:err = 'mutated'
  )
)
"#;
    let errs = analyze_src(mutate_err).unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("somente-leitura")));

    // shadowing de err com variável global
    let shadow_global = r#"
vars(
  text: err
)
main(
  try (
    throw 'x'
  ) catch (err) (
    console:printLine(err)
  )
)
"#;
    assert!(analyze_src(shadow_global).is_err());

    // shadowing de err com parâmetro de bloco
    let shadow_param = r#"
worker(text: err)(
  try (
    throw 'x'
  ) catch (err) (
    console:printLine(err)
  )
)
"#;
    assert!(analyze_src(shadow_param).is_err());

    // shadowing de err com vars local
    let shadow_local = r#"
main(
  vars(
    text: err
  )
  try (
    throw 'x'
  ) catch (err) (
    console:printLine(err)
  )
)
"#;
    assert!(analyze_src(shadow_local).is_err());

    // shadowing de err com variável de for
    let shadow_for = r#"
main(
  for (err in 0..2) (
    try (
      throw 'x'
    ) catch (err) (
      console:printLine(err)
    )
  )
)
"#;
    assert!(analyze_src(shadow_for).is_err());

    // shadowing de err com catch externo
    let shadow_outer_catch = r#"
main(
  try (
    throw 'outer'
  ) catch (err) (
    try (
      throw 'inner'
    ) catch (err) (
      console:printLine(err)
    )
  )
)
"#;
    assert!(analyze_src(shadow_outer_catch).is_err());

    // let dentro de try e dentro de catch
    let let_in_try = r#"
vars(
  num: a, b
)
main(
  try (
    let (a + 1 = b)
  ) catch (err) (
    console:printLine(err)
  )
)
"#;
    assert!(analyze_src(let_in_try).is_err());

    let let_in_catch = r#"
vars(
  num: a, b
)
main(
  try (
    attribute:a = 1
  ) catch (err) (
    let (a + 1 = b)
  )
)
"#;
    assert!(analyze_src(let_in_catch).is_err());

    // vars local dentro de try e dentro de catch
    let vars_in_try = r#"
main(
  try (
    vars(
      num: x
    )
  ) catch (err) (
    console:printLine(err)
  )
)
"#;
    assert!(analyze_src(vars_in_try).is_err());

    let vars_in_catch = r#"
main(
  try (
    console:printLine('ok')
  ) catch (err) (
    vars(
      num: x
    )
  )
)
"#;
    assert!(analyze_src(vars_in_catch).is_err());

    // fn com try/catch onde apenas um ramo retorna (sem retorno garantido)
    let only_try_returns = r#"
fn halfTry(num: x) -> num (
  try (
    return x
  ) catch (err) (
    vars(
      num: ignored
    )
  )
)
"#;
    assert!(analyze_src(only_try_returns).is_err());

    let only_catch_returns = r#"
fn halfCatch(num: x) -> num (
  try (
    if x < 0 then throw 'neg'
  ) catch (err) (
    return 0
  )
)
"#;
    assert!(analyze_src(only_catch_returns).is_err());
}

#[test]
fn accepts_valid_v09_time_and_http_in_blocks() {
    let src = r#"
struct ApiReply(
  bool: ok
  text: echo
)

main(
  vars(
    num: t0, elapsed
    text: baseUrl, body, postRes
    ApiReply: reply
  )

  attribute:baseUrl = 'http://127.0.0.1:8080'
  attribute:t0 = time:now()
  time:sleep(10)
  attribute:elapsed = time:now() - t0

  try (
    attribute:body = http:get(baseUrl)
    attribute:postRes = http:post(baseUrl, 'hello')
    attribute:reply = json:parse(http:postJson(baseUrl, '{"ping":true}'))
    console:printLine(body ' ' postRes ' ' (reply.echo) ' ' elapsed)
  ) catch (err) (
    console:printLine('http err: ' err)
  )
)

load:main()
"#;
    let ctx = analyze_src(src).expect("time: e http: válidos em blocos devem passar");
    assert_eq!(ctx.json_parse_types.len(), 1);
}

#[test]
fn rejects_invalid_v09_time_and_http() {
    // time: e http: dentro de fn (impuros)
    assert!(analyze_src("fn bad() -> num (\n  return time:now()\n)").is_err());
    assert!(analyze_src("fn bad() -> num (\n  time:sleep(10)\n  return 0\n)").is_err());
    assert!(analyze_src("fn bad() -> text (\n  return http:get('http://127.0.0.1')\n)").is_err());
    assert!(analyze_src(
        "fn bad() -> text (\n  return http:post('http://127.0.0.1', 'a')\n)"
    )
    .is_err());
    assert!(analyze_src(
        "fn bad() -> text (\n  return http:postJson('http://127.0.0.1', '{}')\n)"
    )
    .is_err());

    // time: e http: dentro de let (impuros)
    assert!(analyze_src("vars(\n  num: t\n)\nmain(\n  let (time:now() = t)\n)").is_err());
    assert!(analyze_src("vars(\n  num: t\n)\nmain(\n  let (time:sleep(10) = t)\n)").is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  let (http:get('http://127.0.0.1') = r)\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  let (http:post('http://127.0.0.1', 'x') = r)\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  let (http:postJson('http://127.0.0.1', '{}') = r)\n)"
    )
    .is_err());

    // time:sleep(10) em posição de expressão (void)
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = time:sleep(10)\n)").is_err());

    // Tipos e aridade inválidos em time:
    assert!(analyze_src("vars(\n  num: n\n)\nmain(\n  attribute:n = time:now(1)\n)").is_err());
    assert!(analyze_src("main(\n  time:sleep()\n)").is_err());
    assert!(analyze_src("main(\n  time:sleep('10')\n)").is_err());
    assert!(analyze_src("main(\n  time:sleep(10, 20)\n)").is_err());

    // Tipos e aridade inválidos em http:
    assert!(analyze_src("vars(\n  text: r\n)\nmain(\n  attribute:r = http:get()\n)").is_err());
    assert!(analyze_src("vars(\n  text: r\n)\nmain(\n  attribute:r = http:get(123)\n)").is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  attribute:r = http:get('http://a', 'b')\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  attribute:r = http:post('http://a')\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  attribute:r = http:post('http://a', 123)\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  attribute:r = http:postJson(123, '{}')\n)"
    )
    .is_err());
    assert!(analyze_src(
        "vars(\n  text: r\n)\nmain(\n  attribute:r = http:postJson('http://a', 42)\n)"
    )
    .is_err());
}

#[test]
fn accepts_valid_list_remove_at_in_stmt_expr_struct_path_and_fn() {
    let src = r#"
struct Profile(
  list<text>: tags
)

struct User(
  Profile: profile
)

fn removeFirst(list<num>: xs) -> num (
  vars(
    list<num>: copy
    num: removed
  )
  attribute:copy = list:concat(xs, [])
  attribute:removed = list:removeAt(copy, 0)
  return removed
)

vars(
  list<num>: scores
  num: dropped, res
  text: droppedTag
  User: user
)

main(
  attribute:scores = [10, 20, 30]
  list:removeAt(scores, 0)
  attribute:dropped = list:removeAt(scores, 1)
  attribute:user = User(profile = Profile(tags = ['a', 'b']))
  attribute:droppedTag = list:removeAt(user.profile.tags, 0)
  list:removeAt(user.profile.tags, 0)
  attribute:res = removeFirst([1, 2, 3])
  console:printLine('dropped=' dropped ', tag=' droppedTag ', res=' res)
)
"#;
    analyze_src(src).expect("list:removeAt válido deve passar na análise semântica");
}

#[test]
fn rejects_invalid_list_remove_at() {
    // Bloqueado em parâmetro de fn
    let fn_param = r#"
fn bad(list<num>: xs) -> num (
  return list:removeAt(xs, 0)
)
"#;
    assert!(analyze_src(fn_param).is_err());

    // Bloqueado em parâmetro de bloco
    let block_param = r#"
worker(list<num>: xs)(
  list:removeAt(xs, 0)
)
"#;
    assert!(analyze_src(block_param).is_err());

    // Bloqueado em global dentro de fn
    let global_in_fn = r#"
vars(
  list<num>: xs
)
fn bad() -> num (
  return list:removeAt(xs, 0)
)
"#;
    assert!(analyze_src(global_in_fn).is_err());

    // Bloqueado em caminho de struct de parâmetro de fn
    let param_struct_path = r#"
struct User(
  list<text>: tags
)
fn bad(User: u) -> text (
  return list:removeAt(u.tags, 0)
)
"#;
    assert!(analyze_src(param_struct_path).is_err());

    // Bloqueado dentro de fórmula let
    let in_let = r#"
vars(
  list<num>: xs
  num: x
)
main(
  let (list:removeAt(xs, 0) = x)
)
"#;
    assert!(analyze_src(in_let).is_err());

    // Bloqueado em alvo de let
    let on_let_target = r#"
vars(
  list<num>: a, b
)
main(
  let (list:concat(a, []) = b)
  list:removeAt(b, 0)
)
"#;
    assert!(analyze_src(on_let_target).is_err());

    // Índice não-num
    let bad_idx_text = r#"
vars(
  list<num>: xs
)
main(
  list:removeAt(xs, '0')
)
"#;
    assert!(analyze_src(bad_idx_text).is_err());

    let bad_idx_bool = r#"
vars(
  list<num>: xs
)
main(
  list:removeAt(xs, true)
)
"#;
    assert!(analyze_src(bad_idx_bool).is_err());

    // Aridade errada
    assert!(analyze_src("vars(\n  list<num>: xs\n)\nmain(\n  list:removeAt(xs)\n)").is_err());
    assert!(analyze_src("vars(\n  list<num>: xs\n)\nmain(\n  list:removeAt(xs, 0, 1)\n)").is_err());
}

#[test]
fn pure_fn_scope_isolates_from_global_vars_but_keeps_local_shadowing_errors() {
    // Em fn pura, parâmetro, vars local, for e catch podem ter o mesmo nome de variáveis globais
    let valid_isolated = r#"
vars(
  num: targetId, acc, i
  text: err
  list<num>: items
)

fn findAndCompute(list<num>: items, num: targetId) -> num (
  vars(
    num: acc
  )
  for (i in 0..list:len(items)) (
    if items[i] == targetId then
      attribute:acc = acc + i
    end
  )
  try (
    if acc < 0 then throw 'neg'
  ) catch (err) (
    return text:len(err)
  )
  return acc
)

main(
  attribute:items = [10, 20, 30]
  attribute:targetId = 20
  attribute:acc = findAndCompute(items, targetId)
  console:printLine(acc ' ' i ' ' err)
)
"#;
    analyze_src(valid_isolated)
        .expect("fn pura deve isolar parâmetro, vars local, for e catch de vars globais");

    // Colisão interna na própria fn continua sendo rejeitada
    let local_vs_param = r#"
fn bad(num: x) -> num (
  vars(
    num: x
  )
  return x
)
"#;
    assert!(analyze_src(local_vs_param).is_err());

    let for_vs_param = r#"
fn bad(num: i) -> num (
  for (i in 0..3) (
    return i
  )
  return 0
)
"#;
    assert!(analyze_src(for_vs_param).is_err());

    let catch_vs_local = r#"
fn bad() -> num (
  vars(
    text: err
  )
  try (
    throw 'x'
  ) catch (err) (
    return text:len(err)
  )
  return 0
)
"#;
    assert!(analyze_src(catch_vs_local).is_err());
}
