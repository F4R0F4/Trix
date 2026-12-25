use trix::lexer::Lexer;
use trix::parser::{ast::*, parser::Parser};

fn parse(src: &str) -> Result<Program, trix::parser::parser::ParseError> {
    let tokens = Lexer::new(src).tokenize().expect("lexer ok");
    Parser::new(tokens).parse_program()
}

#[test]
fn parses_unary_inside_arithmetic_expr() {
    let prog = parse("main(\n  attribute:x = 2 * -10\n)").unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    let Stmt::Attribute { value, .. } = &block.body[0] else {
        panic!("Esperado Attribute");
    };
    let ExprKind::Binary {
        op: BinOp::Mul,
        right,
        ..
    } = &value.kind
    else {
        panic!("Esperado Binary Mul");
    };
    assert!(matches!(right.kind, ExprKind::Unary { op: UnaryOp::Neg, .. }));
}

#[test]
fn parses_single_parenthesized_expr_as_expr_not_interp() {
    let prog = parse("main(\n  console:printLine((v1 * 2))\n)").unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    let Stmt::Call { args, .. } = &block.body[0] else {
        panic!("Esperado Call");
    };
    assert_eq!(args.len(), 1);
    assert!(matches!(args[0], CallArg::Expr(_)));
}

#[test]
fn parses_interpolation_and_multiple_args() {
    let prog = parse(
        "main(\n  console:printLine('Resultado: ' (v1 * 2))\n  console:printLine(v1, v2)\n)",
    )
    .unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    let Stmt::Call { args: args1, .. } = &block.body[0] else {
        panic!("Esperado Call 1");
    };
    assert!(matches!(&args1[0], CallArg::Interpolated(parts) if parts.len() == 2));

    let Stmt::Call { args: args2, .. } = &block.body[1] else {
        panic!("Esperado Call 2");
    };
    assert_eq!(args2.len(), 2);
    assert!(matches!(args2[0], CallArg::Expr(_)));
    assert!(matches!(args2[1], CallArg::Expr(_)));
}

#[test]
fn parses_unary_minus() {
    assert!(parse("main(\n  attribute:v1 = -10\n  attribute:v2 = -v1\n)").is_ok());
}

#[test]
fn rejects_chained_comparison() {
    assert!(parse("main(\n  if a > b > c then\n    kill:main()\n  end\n)").is_err());
    assert!(parse("main(\n  if a or b == 0 == 1 then\n    kill:main()\n  end\n)").is_err());
}

#[test]
fn parses_vars_and_if_with_newlines() {
    let src = r#"
vars(
  num:
    v1,
    v2
)
main(
  if v1 > 10
  then
    console:printLine('Maior')
  else
    console:printLine('Menor')
  end
)
"#;
    assert!(parse(src).is_ok());
}

#[test]
fn parses_distributed_conditions() {
    let prog = parse(
        "main(\n  if v1 or v2 == 0 then\n    kill:main()\n  end\n  if a and b >= 5 then\n    kill:main()\n  end\n)",
    )
    .unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    let Stmt::If {
        condition: cond1, ..
    } = &block.body[0]
    else {
        panic!("Esperado If 1");
    };
    assert!(matches!(
        cond1,
        Condition::Distributed {
            left,
            logic: LogicOp::Or,
            right,
            op: CompareOp::EqEq,
            ..
        } if left == "v1" && right == "v2"
    ));
    let Stmt::If {
        condition: cond2, ..
    } = &block.body[1]
    else {
        panic!("Esperado If 2");
    };
    assert!(matches!(
        cond2,
        Condition::Distributed {
            left,
            logic: LogicOp::And,
            right,
            op: CompareOp::GtEq,
            ..
        } if left == "a" && right == "b"
    ));
}

#[test]
fn parses_single_line_if() {
    let prog = parse("main(\n  if hasError == true then kill:main()\n  console:printLine('ok')\n)")
        .unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    assert_eq!(block.body.len(), 2);
    let Stmt::If {
        then_body,
        else_body,
        ..
    } = &block.body[0]
    else {
        panic!("Esperado If inline");
    };
    assert_eq!(then_body.len(), 1);
    assert!(else_body.is_none());
    assert!(matches!(then_body[0], Stmt::Kill { .. }));
}

#[test]
fn parses_pipe_and_let_formula() {
    let prog = parse("main(\n  let (v1 / v2 = result)\n  load:calc() | kill:main()\n)").unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    assert!(matches!(&block.body[0], Stmt::LetFormula { target, .. } if target == "result"));
    assert!(matches!(&block.body[1], Stmt::Pipe { steps, .. } if steps.len() == 2));
}

#[test]
fn parses_calc_example() {
    let src = include_str!("../examples/calc.txr");
    let prog = parse(src).expect("calc.txr deve fazer parse sem erros");
    assert_eq!(prog.items.len(), 3);
}

#[test]
fn parses_not_and_mod_precedence() {
    let prog = parse(
        "main(\n  attribute:r1 = not a == 0\n  attribute:r2 = not a and b\n  attribute:r3 = not not flag\n  attribute:r4 = 1 + 10 % 3\n)",
    )
    .unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };

    // not a == 0 -> not (a == 0)
    let Stmt::Attribute { value: v1, .. } = &block.body[0] else {
        panic!("Esperado Attribute 1");
    };
    assert!(matches!(
        &v1.kind,
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } if matches!(expr.kind, ExprKind::Binary { op: BinOp::EqEq, .. })
    ));

    // not a and b -> (not a) and b
    let Stmt::Attribute { value: v2, .. } = &block.body[1] else {
        panic!("Esperado Attribute 2");
    };
    assert!(matches!(
        &v2.kind,
        ExprKind::Binary {
            op: BinOp::And,
            left,
            ..
        } if matches!(left.kind, ExprKind::Unary { op: UnaryOp::Not, .. })
    ));

    // not not flag -> not (not flag)
    let Stmt::Attribute { value: v3, .. } = &block.body[2] else {
        panic!("Esperado Attribute 3");
    };
    assert!(matches!(
        &v3.kind,
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } if matches!(expr.kind, ExprKind::Unary { op: UnaryOp::Not, .. })
    ));

    // 1 + 10 % 3 -> 1 + (10 % 3)
    let Stmt::Attribute { value: v4, .. } = &block.body[3] else {
        panic!("Esperado Attribute 4");
    };
    assert!(matches!(
        &v4.kind,
        ExprKind::Binary {
            op: BinOp::Add,
            right,
            ..
        } if matches!(right.kind, ExprKind::Binary { op: BinOp::Mod, .. })
    ));
}

#[test]
fn parses_while_for_break_continue() {
    let src = r#"
main(
  while (n < 5) (
    if n == 2 then continue
    if n == 4 then break
    for (i in 0..10) (
      console:printLine(i)
    )
  )
)
"#;
    let prog = parse(src).unwrap();
    let TopLevelItem::Block(block) = &prog.items[0] else {
        panic!("Esperado Block");
    };
    let Stmt::While { body, .. } = &block.body[0] else {
        panic!("Esperado While");
    };
    assert_eq!(body.len(), 3);
    assert!(matches!(
        &body[0],
        Stmt::If { then_body, .. } if matches!(then_body[0], Stmt::Continue { .. })
    ));
    assert!(matches!(
        &body[1],
        Stmt::If { then_body, .. } if matches!(then_body[0], Stmt::Break { .. })
    ));
    assert!(matches!(
        &body[2],
        Stmt::For { var, body: inner, .. } if var == "i" && inner.len() == 1
    ));
}

#[test]
fn parses_block_params_local_vars_and_load_args() {
    let src = r#"
greet(text: name, num: times)(
  vars(
    num: count
  )
  attribute:count = times
  console:printLine('Olá ' name)
)
main(
  load:greet('Arthur', 3)
)
"#;
    let prog = parse(src).unwrap();
    assert_eq!(prog.items.len(), 2);

    let TopLevelItem::Block(greet) = &prog.items[0] else {
        panic!("Esperado Block greet");
    };
    assert_eq!(greet.name, "greet");
    assert_eq!(greet.params.len(), 2);
    assert_eq!(greet.params[0].name, "name");
    assert_eq!(greet.params[0].var_type, VarType::Text);
    assert_eq!(greet.params[1].name, "times");
    assert_eq!(greet.params[1].var_type, VarType::Num);
    assert!(matches!(
        &greet.body[0],
        Stmt::LocalVars { decls, .. } if decls.len() == 1 && decls[0].names == vec!["count"]
    ));

    let TopLevelItem::Block(main) = &prog.items[1] else {
        panic!("Esperado Block main");
    };
    assert!(main.params.is_empty());
    assert!(matches!(
        &main.body[0],
        Stmt::Load { target, args, .. } if target == "greet" && args.len() == 2
    ));
}

#[test]
fn parses_block_params_and_load_args_with_newlines() {
    let src = r#"
greet(
  text:
    name,
  num:
    times
)(
  vars(
    num:
      count
  )
  console:printLine(name)
)
main(
  load:greet(
    'Arthur',
    3
  )
)
"#;
    let prog = parse(src).unwrap();
    let TopLevelItem::Block(greet) = &prog.items[0] else {
        panic!("Esperado Block greet");
    };
    assert_eq!(greet.params.len(), 2);
    assert_eq!(greet.params[0].name, "name");
    assert_eq!(greet.params[1].name, "times");

    let TopLevelItem::Block(main) = &prog.items[1] else {
        panic!("Esperado Block main");
    };
    assert!(matches!(
        &main.body[0],
        Stmt::Load { target, args, .. } if target == "greet" && args.len() == 2
    ));
}

#[test]
fn parses_fn_zero_params_and_recursion() {
    let src = r#"
fn answer() -> num (
  return 42
)

fn add(num: a, num: b) -> num (
  return a + b
)

fn factorial(num: n) -> num (
  if n <= 1 then return 1
  return n * factorial(n - 1)
)

vars(
  num: v1, v2, sum, res
)

main(
  let (add(v1, v2) = sum)
  attribute:res = answer()
  console:printLine(factorial(5))
  console:printLine('5! = ' factorial(5))
)
"#;
    let prog = parse(src).expect("fn v0.3 deve fazer parse sem erros");
    assert_eq!(prog.items.len(), 5);

    let TopLevelItem::FnDef(answer_fn) = &prog.items[0] else {
        panic!("Esperado FnDef answer");
    };
    assert_eq!(answer_fn.name, "answer");
    assert!(answer_fn.params.is_empty());
    assert_eq!(answer_fn.return_type, VarType::Num);
    assert!(matches!(&answer_fn.body[0], Stmt::Return { .. }));

    let TopLevelItem::FnDef(add_fn) = &prog.items[1] else {
        panic!("Esperado FnDef add");
    };
    assert_eq!(add_fn.name, "add");
    assert_eq!(add_fn.params.len(), 2);
    assert_eq!(add_fn.return_type, VarType::Num);

    let TopLevelItem::FnDef(fact_fn) = &prog.items[2] else {
        panic!("Esperado FnDef factorial");
    };
    assert_eq!(fact_fn.name, "factorial");
    assert_eq!(fact_fn.params.len(), 1);
    assert_eq!(fact_fn.return_type, VarType::Num);
    assert!(matches!(
        &fact_fn.body[1],
        Stmt::Return { value, .. }
            if matches!(
                &value.kind,
                ExprKind::Binary { op: BinOp::Mul, right, .. }
                    if matches!(&right.kind, ExprKind::FnCall { name, args } if name == "factorial" && args.len() == 1)
            )
    ));

    let TopLevelItem::Block(main) = &prog.items[4] else {
        panic!("Esperado Block main");
    };
    assert!(matches!(
        &main.body[0],
        Stmt::LetFormula { expr, target, .. }
            if target == "sum" && matches!(&expr.kind, ExprKind::FnCall { name, args } if name == "add" && args.len() == 2)
    ));
    assert!(matches!(
        &main.body[1],
        Stmt::Attribute { target, value, .. }
            if target == "res" && matches!(&value.kind, ExprKind::FnCall { name, args } if name == "answer" && args.is_empty())
    ));
    assert!(matches!(
        &main.body[2],
        Stmt::Call { args, .. }
            if args.len() == 1 && matches!(&args[0], CallArg::Expr(e) if matches!(&e.kind, ExprKind::FnCall { name, .. } if name == "factorial"))
    ));
    assert!(matches!(
        &main.body[3],
        Stmt::Call { args, .. }
            if args.len() == 1 && matches!(&args[0], CallArg::Interpolated(parts) if parts.len() == 2)
    ));
}

#[test]
fn parses_list_types_literals_indexing_calls_and_for_in() {
    let src = r#"
vars(
  list<num>: scores
  list<text>: names
  num: first
)

main(
  attribute:scores = []
  attribute:scores = [1, 2, 3]
  attribute:first = scores[0]
  attribute:scores[0] = 99
  list:push(scores, 10)
  for (s in scores) (
    console:printLine(s)
  )
)
"#;
    let prog = parse(src).expect("sintaxe de listas v0.4 deve fazer parse sem erros");
    assert_eq!(prog.items.len(), 2);

    let TopLevelItem::VarsBlock(decls) = &prog.items[0] else {
        panic!("Esperado VarsBlock");
    };
    assert_eq!(decls[0].var_type, VarType::List(Box::new(VarType::Num)));
    assert_eq!(decls[1].var_type, VarType::List(Box::new(VarType::Text)));

    let TopLevelItem::Block(main) = &prog.items[1] else {
        panic!("Esperado Block main");
    };
    assert_eq!(main.body.len(), 6);

    assert!(matches!(
        &main.body[0],
        Stmt::Attribute { target, value, .. }
            if target == "scores" && matches!(&value.kind, ExprKind::ListLit(elems) if elems.is_empty())
    ));
    assert!(matches!(
        &main.body[1],
        Stmt::Attribute { target, value, .. }
            if target == "scores" && matches!(&value.kind, ExprKind::ListLit(elems) if elems.len() == 3)
    ));
    assert!(matches!(
        &main.body[2],
        Stmt::Attribute { target, value, .. }
            if target == "first" && matches!(&value.kind, ExprKind::Index { .. })
    ));
    assert!(matches!(
        &main.body[3],
        Stmt::AttributeIndex { target, .. } if target == "scores"
    ));
    assert!(matches!(
        &main.body[4],
        Stmt::Call { module, action, args, .. }
            if module == "list" && action == "push" && args.len() == 2
    ));
    assert!(matches!(
        &main.body[5],
        Stmt::For { var, source: ForSource::Iterable(_), body, .. }
            if var == "s" && body.len() == 1
    ));
}

#[test]
fn accepts_nested_list_and_map_types() {
    let prog = parse(
        "vars(\n  list<list<num>>: matrix\n  list<map<text, num>>: rows\n  map<text, list<num>>: groups\n)\nfn ok(list<list<text>>: m) -> list<list<bool>> (\n  return []\n)\n",
    )
    .expect("tipos recursivos de list e map devem fazer parse na v1.2.0");
    let TopLevelItem::VarsBlock(decls) = &prog.items[0] else {
        panic!("Esperado VarsBlock");
    };
    assert_eq!(
        decls[0].var_type,
        VarType::List(Box::new(VarType::List(Box::new(VarType::Num))))
    );
    assert_eq!(
        decls[1].var_type,
        VarType::List(Box::new(VarType::Map(
            Box::new(VarType::Text),
            Box::new(VarType::Num)
        )))
    );
    assert_eq!(
        decls[2].var_type,
        VarType::Map(
            Box::new(VarType::Text),
            Box::new(VarType::List(Box::new(VarType::Num)))
        )
    );
}

#[test]
fn parses_structs_literals_field_access_paths_and_block_params() {
    let src = r#"
struct User(
  text: name
  num: age
  bool: active
)

vars(
  User: user
  list<User>: users
  text: firstName, secondName
)

showUser(User: u)(
  console:printLine('User: ' (u.name))
)

main(
  attribute:user = User(name = 'Ana', age = 25, active = true)
  attribute:user = User()
  attribute:firstName = user.name
  attribute:secondName = users[0].name
  attribute:user.age = 18
  attribute:users[0].age = 18
  load:showUser(user)
)
"#;
    let prog = parse(src).expect("sintaxe de struct v0.5 deve fazer parse sem erros");
    assert_eq!(prog.items.len(), 4);

    let TopLevelItem::StructDef(s) = &prog.items[0] else {
        panic!("Esperado StructDef");
    };
    assert_eq!(s.name, "User");
    assert_eq!(s.fields.len(), 3);
    assert_eq!(s.fields[0].var_type, VarType::Text);
    assert_eq!(s.fields[0].names, vec!["name"]);
    assert_eq!(s.fields[1].var_type, VarType::Num);
    assert_eq!(s.fields[1].names, vec!["age"]);
    assert_eq!(s.fields[2].var_type, VarType::Bool);
    assert_eq!(s.fields[2].names, vec!["active"]);

    let TopLevelItem::VarsBlock(decls) = &prog.items[1] else {
        panic!("Esperado VarsBlock");
    };
    assert_eq!(decls[0].var_type, VarType::Struct("User".into()));
    assert_eq!(
        decls[1].var_type,
        VarType::List(Box::new(VarType::Struct("User".into())))
    );

    let TopLevelItem::Block(show) = &prog.items[2] else {
        panic!("Esperado Block showUser");
    };
    assert_eq!(show.name, "showUser");
    assert_eq!(show.params.len(), 1);
    assert_eq!(show.params[0].var_type, VarType::Struct("User".into()));
    assert_eq!(show.params[0].name, "u");
    assert!(matches!(
        &show.body[0],
        Stmt::Call { module, action, .. } if module == "console" && action == "printLine"
    ));

    let TopLevelItem::Block(main) = &prog.items[3] else {
        panic!("Esperado Block main");
    };
    assert!(main.params.is_empty());
    assert_eq!(main.body.len(), 7);

    // User(name = 'Ana', age = 25, active = true)
    assert!(matches!(
        &main.body[0],
        Stmt::Attribute { target, value, .. }
            if target == "user"
                && matches!(&value.kind, ExprKind::StructLit { name, fields } if name == "User" && fields.len() == 3)
    ));
    // User() -> FnCall sem args (resolvido na semântica/codegen como construtor padrão)
    assert!(matches!(
        &main.body[1],
        Stmt::Attribute { target, value, .. }
            if target == "user"
                && matches!(&value.kind, ExprKind::FnCall { name, args } if name == "User" && args.is_empty())
    ));
    // user.name
    assert!(matches!(
        &main.body[2],
        Stmt::Attribute { target, value, .. }
            if target == "firstName"
                && matches!(&value.kind, ExprKind::FieldAccess { field, .. } if field == "name")
    ));
    // users[0].name
    assert!(matches!(
        &main.body[3],
        Stmt::Attribute { target, value, .. }
            if target == "secondName"
                && matches!(
                    &value.kind,
                    ExprKind::FieldAccess { target: inner, field }
                        if field == "name" && matches!(&inner.kind, ExprKind::Index { .. })
                )
    ));
    // attribute:user.age = 18
    assert!(matches!(
        &main.body[4],
        Stmt::AttributePath { target, steps, .. }
            if target == "user" && steps.len() == 1 && matches!(&steps[0], AccessStep::Field(f) if f == "age")
    ));
    // attribute:users[0].age = 18
    assert!(matches!(
        &main.body[5],
        Stmt::AttributePath { target, steps, .. }
            if target == "users"
                && steps.len() == 2
                && matches!(&steps[0], AccessStep::Index(_))
                && matches!(&steps[1], AccessStep::Field(f) if f == "age")
    ));
}

#[test]
fn parses_v06_stdlib_calls_text_interp_and_mutable_list_path() {
    let src = r#"
struct Profile(
  list<text>: tags
)

struct User(
  text: name
  Profile: profile
)

vars(
  User: user
  text: s, up, raw, p, content
  list<text>: parts
  num: power
)

main(
  attribute:up = text:upper(s)
  attribute:parts = text:split(s, ',')
  console:printLine('len=' text:len(s))
  attribute:power = math:pow(2, 3)
  attribute:raw = json:stringify(user)
  attribute:user = json:parse(raw)
  attribute:content = file:read(p)
  list:push(user.profile.tags, 'x')
)
"#;
    let prog = parse(src).expect("sintaxe v0.6 stdlib e list path deve fazer parse sem erros");
    assert_eq!(prog.items.len(), 4);

    let TopLevelItem::Block(main) = &prog.items[3] else {
        panic!("Esperado Block main");
    };
    assert_eq!(main.body.len(), 8);

    // text:upper(s)
    assert!(matches!(
        &main.body[0],
        Stmt::Attribute { target, value, .. }
            if target == "up"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "text" && action == "upper" && args.len() == 1)
    ));
    // text:split(s, ',')
    assert!(matches!(
        &main.body[1],
        Stmt::Attribute { target, value, .. }
            if target == "parts"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "text" && action == "split" && args.len() == 2)
    ));
    // interpolação com text:len(s)
    assert!(matches!(
        &main.body[2],
        Stmt::Call { module, action, args, .. }
            if module == "console"
                && action == "printLine"
                && args.len() == 1
                && matches!(
                    &args[0],
                    CallArg::Interpolated(parts)
                        if parts.len() == 2
                            && matches!(&parts[1].kind, ExprKind::Call { module: m, action: a, .. } if m == "text" && a == "len")
                )
    ));
    // math:pow(2, 3)
    assert!(matches!(
        &main.body[3],
        Stmt::Attribute { target, value, .. }
            if target == "power"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "math" && action == "pow" && args.len() == 2)
    ));
    // json:stringify(user)
    assert!(matches!(
        &main.body[4],
        Stmt::Attribute { target, value, .. }
            if target == "raw"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "json" && action == "stringify" && args.len() == 1)
    ));
    // json:parse(raw)
    assert!(matches!(
        &main.body[5],
        Stmt::Attribute { target, value, .. }
            if target == "user"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "json" && action == "parse" && args.len() == 1)
    ));
    // file:read(p)
    assert!(matches!(
        &main.body[6],
        Stmt::Attribute { target, value, .. }
            if target == "content"
                && matches!(&value.kind, ExprKind::Call { module, action, args } if module == "file" && action == "read" && args.len() == 1)
    ));
    // list:push(user.profile.tags, 'x')
    assert!(matches!(
        &main.body[7],
        Stmt::Call { module, action, args, .. }
            if module == "list"
                && action == "push"
                && args.len() == 2
                && matches!(
                    &args[0],
                    CallArg::Expr(e)
                        if matches!(&e.kind, ExprKind::FieldAccess { field, .. } if field == "tags")
                )
    ));
}

#[test]
fn parses_import_statements() {
    let src = r#"
import './math_utils.txr'
import './models/user.txr'

main(
  console:printLine('ok')
)
load:main()
"#;
    let prog = parse(src).expect("import statements devem fazer parse sem erros");
    assert_eq!(prog.items.len(), 4);

    assert!(matches!(
        &prog.items[0],
        TopLevelItem::Import { path, .. } if path == "./math_utils.txr"
    ));
    assert!(matches!(
        &prog.items[1],
        TopLevelItem::Import { path, .. } if path == "./models/user.txr"
    ));
    assert!(matches!(&prog.items[2], TopLevelItem::Block(b) if b.name == "main"));
    assert!(matches!(&prog.items[3], TopLevelItem::Stmt(Stmt::Load { target, .. }) if target == "main"));

    // import dentro de bloco deve falhar
    let invalid = "main(\n  import './a.txr'\n)";
    assert!(parse(invalid).is_err());
}

#[test]
fn parses_try_catch_and_throw() {
    let src = r#"
fn checkPositive(num: x) -> num (
  if x <= 0 then throw 'neg'
  return x
)

main(
  try (
    console:printLine('ok=' (checkPositive(-1)))
  ) catch (err) (
    console:printLine('erro: ' err)
  )
)
"#;
    let prog = parse(src).expect("try/catch e throw v0.8 devem fazer parse sem erros");
    assert_eq!(prog.items.len(), 2);

    let TopLevelItem::FnDef(f) = &prog.items[0] else {
        panic!("Esperado FnDef checkPositive");
    };
    assert!(matches!(
        &f.body[0],
        Stmt::If { then_body, .. }
            if then_body.len() == 1
                && matches!(
                    &then_body[0],
                    Stmt::Throw { value, .. }
                        if matches!(&value.kind, ExprKind::StringLit(s) if s == "neg")
                )
    ));

    let TopLevelItem::Block(main) = &prog.items[1] else {
        panic!("Esperado Block main");
    };
    assert_eq!(main.body.len(), 1);
    assert!(matches!(
        &main.body[0],
        Stmt::TryCatch { try_body, err_var, catch_body, .. }
            if err_var == "err" && try_body.len() == 1 && catch_body.len() == 1
    ));
}

#[test]
fn parses_else_if_chain() {
    let src = r#"
main(
  if option == 1 then
    console:printLine('um')
  else if option == 2 then
    console:printLine('dois')
  else if option == 3 then
    console:printLine('tres')
  else
    console:printLine('outro')
  end

  if flag == true then
    console:printLine('a')
  else
    if other == true then
      console:printLine('b')
    end
  end
)
"#;
    let prog = parse(src).expect("else if chain e else multilinha devem fazer parse sem erros");
    let TopLevelItem::Block(main) = &prog.items[0] else {
        panic!("Esperado Block main");
    };
    assert_eq!(main.body.len(), 2);

    // Cadeia else if com único end desaçucarada em else_body aninhado
    let Stmt::If {
        else_body: Some(else1),
        ..
    } = &main.body[0]
    else {
        panic!("Esperado If externo com else_body");
    };
    assert_eq!(else1.len(), 1);
    let Stmt::If {
        else_body: Some(else2),
        ..
    } = &else1[0]
    else {
        panic!("Esperado primeiro else if desaçucarado em Stmt::If");
    };
    assert_eq!(else2.len(), 1);
    let Stmt::If {
        else_body: Some(final_else),
        ..
    } = &else2[0]
    else {
        panic!("Esperado segundo else if desaçucarado em Stmt::If");
    };
    assert_eq!(final_else.len(), 1);
    assert!(matches!(&final_else[0], Stmt::Call { .. }));

    // Retrocompatibilidade: else\n  if ... end\nend
    let Stmt::If {
        else_body: Some(compat_else),
        ..
    } = &main.body[1]
    else {
        panic!("Esperado If retrocompatível");
    };
    assert_eq!(compat_else.len(), 1);
    assert!(matches!(
        &compat_else[0],
        Stmt::If { else_body: None, .. }
    ));
}
