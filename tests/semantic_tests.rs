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
