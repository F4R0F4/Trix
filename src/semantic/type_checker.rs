use std::collections::{HashMap, HashSet};
use crate::lexer::Span;
use crate::parser::ast::*;
use crate::semantic::symbols::{SemanticError, SymbolTable};

#[derive(Debug, Clone)]
struct LocalVarInfo {
    var_type: VarType,
    mutable: bool,
    kind: &'static str,
}

pub fn check_program(
    program: &Program,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
) -> Result<(), Vec<SemanticError>> {
    let mut errors = Vec::new();

    for item in &program.items {
        match item {
            TopLevelItem::VarsBlock(_) => {}
            TopLevelItem::FnDef(f) => {
                let mut locals: HashMap<String, LocalVarInfo> = HashMap::new();
                for param in &f.params {
                    let collides_global = symbols.vars.contains_key(&param.name);
                    let collides_local = locals.contains_key(&param.name);
                    if collides_global {
                        errors.push(SemanticError {
                            message: format!(
                                "Parâmetro '{}' da função '{}' não pode ter o mesmo nome de uma variável global",
                                param.name, f.name
                            ),
                            span: param.span,
                        });
                    }
                    if collides_local {
                        errors.push(SemanticError {
                            message: format!(
                                "Parâmetro '{}' já declarado na função '{}'",
                                param.name, f.name
                            ),
                            span: param.span,
                        });
                    }
                    if !collides_global && !collides_local {
                        locals.insert(
                            param.name.clone(),
                            LocalVarInfo {
                                var_type: param.var_type.clone(),
                                mutable: false,
                                kind: "parâmetro",
                            },
                        );
                    }
                }
                for stmt in &f.body {
                    check_stmt(
                        stmt,
                        symbols,
                        let_targets,
                        0,
                        true,
                        false,
                        Some(&f.return_type),
                        &mut locals,
                        &mut errors,
                    );
                }
                if !stmts_always_return(&f.body) {
                    errors.push(SemanticError {
                        message: format!(
                            "Função '{}' deve retornar um valor do tipo {:?} em todos os caminhos de execução",
                            f.name, f.return_type
                        ),
                        span: f.span,
                    });
                }
            }
            TopLevelItem::Block(block) => {
                let mut locals: HashMap<String, LocalVarInfo> = HashMap::new();
                for param in &block.params {
                    let collides_global = symbols.vars.contains_key(&param.name);
                    let collides_local = locals.contains_key(&param.name);
                    if collides_global {
                        errors.push(SemanticError {
                            message: format!(
                                "Parâmetro '{}' do bloco '{}' não pode ter o mesmo nome de uma variável global",
                                param.name, block.name
                            ),
                            span: param.span,
                        });
                    }
                    if collides_local {
                        errors.push(SemanticError {
                            message: format!(
                                "Parâmetro '{}' já declarado no bloco '{}'",
                                param.name, block.name
                            ),
                            span: param.span,
                        });
                    }
                    if !collides_global && !collides_local {
                        locals.insert(
                            param.name.clone(),
                            LocalVarInfo {
                                var_type: param.var_type.clone(),
                                mutable: false,
                                kind: "parâmetro",
                            },
                        );
                    }
                }
                for stmt in &block.body {
                    check_stmt(
                        stmt,
                        symbols,
                        let_targets,
                        0,
                        true,
                        false,
                        None,
                        &mut locals,
                        &mut errors,
                    );
                }
            }
            TopLevelItem::Stmt(stmt) => {
                let mut locals: HashMap<String, LocalVarInfo> = HashMap::new();
                check_stmt(
                    stmt,
                    symbols,
                    let_targets,
                    0,
                    false,
                    false,
                    None,
                    &mut locals,
                    &mut errors,
                )
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[allow(clippy::too_many_arguments)]
fn check_stmt(
    stmt: &Stmt,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    loop_depth: usize,
    in_block: bool,
    in_nested_scope: bool,
    fn_ctx: Option<&VarType>,
    locals: &mut HashMap<String, LocalVarInfo>,
    errors: &mut Vec<SemanticError>,
) {
    match stmt {
        Stmt::LocalVars { decls, span } => {
            if !in_block || in_nested_scope {
                errors.push(SemanticError {
                    message: "Bloco 'vars(...)' local só pode ser declarado diretamente no corpo de um bloco"
                        .to_string(),
                    span: *span,
                });
                return;
            }

            for decl in decls {
                for name in &decl.names {
                    let collides_global = symbols.vars.contains_key(name);
                    let prev_local = locals.get(name).map(|v| v.kind);
                    if collides_global {
                        errors.push(SemanticError {
                            message: format!(
                                "Variável local '{}' não pode ter o mesmo nome de uma variável global",
                                name
                            ),
                            span: decl.span,
                        });
                    }
                    if let Some(kind) = prev_local {
                        errors.push(SemanticError {
                            message: format!(
                                "Variável local '{}' já declarada como {} neste bloco",
                                name, kind
                            ),
                            span: decl.span,
                        });
                    }
                    if !collides_global && prev_local.is_none() {
                        locals.insert(
                            name.clone(),
                            LocalVarInfo {
                                var_type: decl.var_type.clone(),
                                mutable: true,
                                kind: "variável local",
                            },
                        );
                    }
                }
            }
        }

        Stmt::Attribute {
            target,
            value,
            span,
        } => {
            if let Some(info) = locals.get(target).cloned() {
                if !info.mutable {
                    errors.push(SemanticError {
                        message: format!(
                            "Não é permitido usar 'attribute:{}' porque '{}' é {} somente-leitura",
                            target, target, info.kind
                        ),
                        span: *span,
                    });
                    return;
                }
                if let Some(val_ty) = infer_expr(value, symbols, locals, fn_ctx, errors) {
                    if val_ty != info.var_type {
                        errors.push(SemanticError {
                            message: format!(
                                "Tipo incompatível em 'attribute:{}': esperado {:?}, recebido {:?}",
                                target, info.var_type, val_ty
                            ),
                            span: value.span,
                        });
                    }
                }
                return;
            }

            if fn_ctx.is_some() {
                if symbols.vars.contains_key(target) {
                    errors.push(SemanticError {
                        message: format!(
                            "Função pura 'fn' não pode modificar a variável global '{}'",
                            target
                        ),
                        span: *span,
                    });
                } else {
                    errors.push(SemanticError {
                        message: format!("Variável '{}' não declarada", target),
                        span: *span,
                    });
                }
                return;
            }

            let Some(var) = symbols.vars.get(target) else {
                errors.push(SemanticError {
                    message: format!("Variável '{}' não declarada em vars(...)", target),
                    span: *span,
                });
                return;
            };

            if let_targets.contains(target) {
                errors.push(SemanticError {
                    message: format!(
                        "Não é permitido usar 'attribute:{}' porque '{}' é alvo de uma fórmula 'let'",
                        target, target
                    ),
                    span: *span,
                });
            }

            if let Some(val_ty) = infer_expr(value, symbols, locals, fn_ctx, errors) {
                if val_ty != var.var_type {
                    errors.push(SemanticError {
                        message: format!(
                            "Tipo incompatível em 'attribute:{}': esperado {:?}, recebido {:?}",
                            target, var.var_type, val_ty
                        ),
                        span: value.span,
                    });
                }
            }
        }

        Stmt::LetFormula { expr, target, span } => {
            if fn_ctx.is_some() {
                errors.push(SemanticError {
                    message: "Função pura 'fn' não pode declarar fórmulas 'let'".to_string(),
                    span: *span,
                });
                return;
            }

            if let Some(info) = locals.get(target) {
                errors.push(SemanticError {
                    message: format!(
                        "Não é permitido usar {} '{}' como destino de uma fórmula 'let'",
                        info.kind, target
                    ),
                    span: *span,
                });
                return;
            }

            check_no_locals_in_expr(expr, locals, errors);

            let Some(var) = symbols.vars.get(target) else {
                errors.push(SemanticError {
                    message: format!(
                        "Variável de destino '{}' não declarada em vars(...)",
                        target
                    ),
                    span: *span,
                });
                return;
            };

            if let Some(expr_ty) = infer_expr(expr, symbols, locals, fn_ctx, errors) {
                if expr_ty != var.var_type {
                    errors.push(SemanticError {
                        message: format!(
                            "Tipo incompatível em 'let (... = {})': esperado {:?}, recebido {:?}",
                            target, var.var_type, expr_ty
                        ),
                        span: expr.span,
                    });
                }
            }
        }

        Stmt::Load { target, args, span } => {
            if fn_ctx.is_some() {
                errors.push(SemanticError {
                    message: format!("Função pura 'fn' não pode usar 'load:{}'", target),
                    span: *span,
                });
                return;
            }

            let Some(param_types) = symbols.blocks.get(target) else {
                errors.push(SemanticError {
                    message: format!("Bloco '{}' não declarado", target),
                    span: *span,
                });
                return;
            };

            if args.len() != param_types.len() {
                errors.push(SemanticError {
                    message: format!(
                        "Bloco '{}' espera {} argumento(s), mas recebeu {}",
                        target,
                        param_types.len(),
                        args.len()
                    ),
                    span: *span,
                });
            }

            for (i, arg) in args.iter().enumerate() {
                if let Some(arg_ty) = infer_expr(arg, symbols, locals, fn_ctx, errors) {
                    if let Some(expected_ty) = param_types.get(i) {
                        if arg_ty != *expected_ty {
                            errors.push(SemanticError {
                                message: format!(
                                    "Tipo incompatível no argumento {} de 'load:{}': esperado {:?}, recebido {:?}",
                                    i + 1,
                                    target,
                                    expected_ty,
                                    arg_ty
                                ),
                                span: arg.span,
                            });
                        }
                    }
                }
            }
        }

        Stmt::Kill { target, span } => {
            if fn_ctx.is_some() {
                errors.push(SemanticError {
                    message: format!("Função pura 'fn' não pode usar 'kill:{}'", target),
                    span: *span,
                });
                return;
            }
            if !symbols.blocks.contains_key(target) {
                errors.push(SemanticError {
                    message: format!("Bloco '{}' não declarado", target),
                    span: *span,
                });
            }
        }

        Stmt::Call {
            module,
            action,
            args,
            span,
        } => {
            check_call(
                module,
                action,
                args,
                *span,
                symbols,
                locals,
                fn_ctx,
                errors,
                false,
            );
        }

        Stmt::Pipe { steps, .. } => {
            for step in steps {
                check_stmt(
                    step,
                    symbols,
                    let_targets,
                    loop_depth,
                    in_block,
                    in_nested_scope,
                    fn_ctx,
                    locals,
                    errors,
                );
            }
        }

        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            check_condition(condition, symbols, locals, fn_ctx, errors);
            for s in then_body {
                check_stmt(
                    s,
                    symbols,
                    let_targets,
                    loop_depth,
                    in_block,
                    true,
                    fn_ctx,
                    locals,
                    errors,
                );
            }
            if let Some(else_stmts) = else_body {
                for s in else_stmts {
                    check_stmt(
                        s,
                        symbols,
                        let_targets,
                        loop_depth,
                        in_block,
                        true,
                        fn_ctx,
                        locals,
                        errors,
                    );
                }
            }
        }

        Stmt::While {
            condition, body, ..
        } => {
            check_condition(condition, symbols, locals, fn_ctx, errors);
            for s in body {
                check_stmt(
                    s,
                    symbols,
                    let_targets,
                    loop_depth + 1,
                    in_block,
                    true,
                    fn_ctx,
                    locals,
                    errors,
                );
            }
        }

        Stmt::For {
            var,
            start,
            end,
            body,
            span,
        } => {
            if let Some(st) = infer_expr(start, symbols, locals, fn_ctx, errors) {
                if st != VarType::Num {
                    errors.push(SemanticError {
                        message: format!(
                            "Início do intervalo em 'for' deve ser Num, recebido {:?}",
                            st
                        ),
                        span: start.span,
                    });
                }
            }
            if let Some(et) = infer_expr(end, symbols, locals, fn_ctx, errors) {
                if et != VarType::Num {
                    errors.push(SemanticError {
                        message: format!(
                            "Fim do intervalo em 'for' deve ser Num, recebido {:?}",
                            et
                        ),
                        span: end.span,
                    });
                }
            }

            let collides_global = symbols.vars.contains_key(var);
            let prev_local = locals.get(var).map(|v| v.kind);
            if collides_global {
                errors.push(SemanticError {
                    message: format!(
                        "Variável de iteração '{}' do 'for' não pode ter o mesmo nome de uma variável global",
                        var
                    ),
                    span: *span,
                });
            }
            if let Some(kind) = prev_local {
                errors.push(SemanticError {
                    message: format!(
                        "Variável de iteração '{}' do 'for' colide com {} já declarada no escopo",
                        var, kind
                    ),
                    span: *span,
                });
            }

            let inserted = if !collides_global && prev_local.is_none() {
                locals.insert(
                    var.clone(),
                    LocalVarInfo {
                        var_type: VarType::Num,
                        mutable: false,
                        kind: "variável de iteração de 'for'",
                    },
                );
                true
            } else {
                false
            };
            for s in body {
                check_stmt(
                    s,
                    symbols,
                    let_targets,
                    loop_depth + 1,
                    in_block,
                    true,
                    fn_ctx,
                    locals,
                    errors,
                );
            }
            if inserted {
                locals.remove(var);
            }
        }

        Stmt::Break { span } => {
            if loop_depth == 0 {
                errors.push(SemanticError {
                    message: "'break' só pode ser usado dentro de um loop ('while' ou 'for')"
                        .to_string(),
                    span: *span,
                });
            }
        }

        Stmt::Continue { span } => {
            if loop_depth == 0 {
                errors.push(SemanticError {
                    message: "'continue' só pode ser usado dentro de um loop ('while' ou 'for')"
                        .to_string(),
                    span: *span,
                });
            }
        }

        Stmt::Return { value, span } => {
            let Some(expected) = fn_ctx else {
                errors.push(SemanticError {
                    message: "'return' só pode ser usado dentro de 'fn'".to_string(),
                    span: *span,
                });
                return;
            };
            if let Some(val_ty) = infer_expr(value, symbols, locals, fn_ctx, errors) {
                if val_ty != *expected {
                    errors.push(SemanticError {
                        message: format!(
                            "Tipo de retorno incompatível: esperado {:?}, recebido {:?}",
                            expected, val_ty
                        ),
                        span: value.span,
                    });
                }
            }
        }
    }
}

fn stmts_always_return(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_always_return)
}

fn stmt_always_return(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } => true,
        Stmt::If {
            then_body,
            else_body: Some(else_stmts),
            ..
        } => stmts_always_return(then_body) && stmts_always_return(else_stmts),
        Stmt::Pipe { steps, .. } => stmts_always_return(steps),
        _ => false,
    }
}

fn check_no_locals_in_expr(
    expr: &Expr,
    locals: &HashMap<String, LocalVarInfo>,
    errors: &mut Vec<SemanticError>,
) {
    match &expr.kind {
        ExprKind::Ident(name) => {
            if let Some(info) = locals.get(name) {
                errors.push(SemanticError {
                    message: format!(
                        "Fórmula 'let' não pode referenciar {} '{}' do escopo local",
                        info.kind, name
                    ),
                    span: expr.span,
                });
            }
        }
        ExprKind::Unary { expr: inner, .. } => check_no_locals_in_expr(inner, locals, errors),
        ExprKind::Binary { left, right, .. } => {
            check_no_locals_in_expr(left, locals, errors);
            check_no_locals_in_expr(right, locals, errors);
        }
        ExprKind::Call { args, .. } => {
            for arg in args {
                match arg {
                    CallArg::Expr(e) => check_no_locals_in_expr(e, locals, errors),
                    CallArg::Interpolated(parts) => {
                        for p in parts {
                            check_no_locals_in_expr(p, locals, errors);
                        }
                    }
                }
            }
        }
        ExprKind::FnCall { args, .. } => {
            for arg in args {
                check_no_locals_in_expr(arg, locals, errors);
            }
        }
        ExprKind::Number(_) | ExprKind::StringLit(_) | ExprKind::Bool(_) => {}
    }
}

fn resolve_var_type(
    name: &str,
    symbols: &SymbolTable,
    locals: &HashMap<String, LocalVarInfo>,
    pure_fn: bool,
) -> Option<VarType> {
    locals.get(name).map(|v| v.var_type.clone()).or_else(|| {
        if pure_fn {
            None
        } else {
            symbols.vars.get(name).map(|v| v.var_type.clone())
        }
    })
}

fn check_condition(
    cond: &Condition,
    symbols: &SymbolTable,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    errors: &mut Vec<SemanticError>,
) {
    match cond {
        Condition::Expr(expr) => {
            if let Some(ty) = infer_expr(expr, symbols, locals, fn_ctx, errors) {
                if ty != VarType::Bool {
                    errors.push(SemanticError {
                        message: format!("Condição do 'if'/'while' deve ser Bool, recebido {:?}", ty),
                        span: expr.span,
                    });
                }
            }
        }
        Condition::Distributed {
            left,
            right,
            op,
            value,
            span,
            ..
        } => {
            let pure_fn = fn_ctx.is_some();
            let left_ty = resolve_var_type(left, symbols, locals, pure_fn);
            let right_ty = resolve_var_type(right, symbols, locals, pure_fn);
            let val_ty = infer_expr(value, symbols, locals, fn_ctx, errors);

            if left_ty.is_none() {
                let message = if pure_fn && symbols.vars.contains_key(left) {
                    format!("Função pura 'fn' não pode ler a variável global '{}'", left)
                } else {
                    format!("Variável '{}' não declarada", left)
                };
                errors.push(SemanticError {
                    message,
                    span: *span,
                });
            }
            if right_ty.is_none() {
                let message = if pure_fn && symbols.vars.contains_key(right) {
                    format!("Função pura 'fn' não pode ler a variável global '{}'", right)
                } else {
                    format!("Variável '{}' não declarada", right)
                };
                errors.push(SemanticError {
                    message,
                    span: *span,
                });
            }

            if let (Some(lt), Some(rt), Some(vt)) = (left_ty, right_ty, val_ty) {
                let is_order_op = matches!(
                    op,
                    CompareOp::Lt | CompareOp::LtEq | CompareOp::Gt | CompareOp::GtEq
                );
                if is_order_op && (lt != VarType::Num || rt != VarType::Num || vt != VarType::Num) {
                    errors.push(SemanticError {
                        message: "Operadores de ordem (<, <=, >, >=) exigem tipo Num".to_string(),
                        span: *span,
                    });
                } else if lt != vt || rt != vt {
                    errors.push(SemanticError {
                        message: format!(
                            "Comparação distribuída incompatível: {:?} e {:?} comparados com {:?}",
                            lt, rt, vt
                        ),
                        span: *span,
                    });
                }
            }
        }
    }
}

fn infer_expr(
    expr: &Expr,
    symbols: &SymbolTable,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    match &expr.kind {
        ExprKind::Number(_) => Some(VarType::Num),
        ExprKind::StringLit(_) => Some(VarType::Text),
        ExprKind::Bool(_) => Some(VarType::Bool),
        ExprKind::Ident(name) => {
            let pure_fn = fn_ctx.is_some();
            match resolve_var_type(name, symbols, locals, pure_fn) {
                Some(ty) => Some(ty),
                None => {
                    let message = if pure_fn && symbols.vars.contains_key(name) {
                        format!("Função pura 'fn' não pode ler a variável global '{}'", name)
                    } else {
                        format!("Variável '{}' não declarada", name)
                    };
                    errors.push(SemanticError {
                        message,
                        span: expr.span,
                    });
                    None
                }
            }
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => {
            let ty = infer_expr(inner, symbols, locals, fn_ctx, errors)?;
            if ty != VarType::Num {
                errors.push(SemanticError {
                    message: format!("Operador unário '-' exige Num, recebido {:?}", ty),
                    span: expr.span,
                });
                return None;
            }
            Some(VarType::Num)
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => {
            let ty = infer_expr(inner, symbols, locals, fn_ctx, errors)?;
            if ty != VarType::Bool {
                errors.push(SemanticError {
                    message: format!("Operador unário 'not' exige Bool, recebido {:?}", ty),
                    span: expr.span,
                });
                return None;
            }
            Some(VarType::Bool)
        }
        ExprKind::Binary { left, op, right } => {
            let lt = infer_expr(left, symbols, locals, fn_ctx, errors)?;
            let rt = infer_expr(right, symbols, locals, fn_ctx, errors)?;
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                    if lt == VarType::Num && rt == VarType::Num {
                        Some(VarType::Num)
                    } else {
                        errors.push(SemanticError {
                            message: format!(
                                "Operação aritmética {:?} exige Num, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                            span: expr.span,
                        });
                        None
                    }
                }
                BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                    if lt == VarType::Num && rt == VarType::Num {
                        Some(VarType::Bool)
                    } else {
                        errors.push(SemanticError {
                            message: format!(
                                "Comparação {:?} exige Num, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                            span: expr.span,
                        });
                        None
                    }
                }
                BinOp::EqEq | BinOp::NotEq => {
                    if lt == rt {
                        Some(VarType::Bool)
                    } else {
                        errors.push(SemanticError {
                            message: format!(
                                "Igualdade {:?} entre tipos incompatíveis: {:?} e {:?}",
                                op, lt, rt
                            ),
                            span: expr.span,
                        });
                        None
                    }
                }
                BinOp::And | BinOp::Or => {
                    if lt == VarType::Bool && rt == VarType::Bool {
                        Some(VarType::Bool)
                    } else {
                        errors.push(SemanticError {
                            message: format!(
                                "Operador lógico {:?} exige Bool, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                            span: expr.span,
                        });
                        None
                    }
                }
            }
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => check_call(
            module, action, args, expr.span, symbols, locals, fn_ctx, errors, true,
        ),
        ExprKind::FnCall { name, args } => {
            let Some(sig) = symbols.functions.get(name) else {
                errors.push(SemanticError {
                    message: format!("Função '{}' não declarada", name),
                    span: expr.span,
                });
                return None;
            };

            if args.len() != sig.params.len() {
                errors.push(SemanticError {
                    message: format!(
                        "Função '{}' espera {} argumento(s), mas recebeu {}",
                        name,
                        sig.params.len(),
                        args.len()
                    ),
                    span: expr.span,
                });
            }

            for (i, arg) in args.iter().enumerate() {
                if let Some(arg_ty) = infer_expr(arg, symbols, locals, fn_ctx, errors) {
                    if let Some(expected_ty) = sig.params.get(i) {
                        if arg_ty != *expected_ty {
                            errors.push(SemanticError {
                                message: format!(
                                    "Tipo incompatível no argumento {} de '{}': esperado {:?}, recebido {:?}",
                                    i + 1,
                                    name,
                                    expected_ty,
                                    arg_ty
                                ),
                                span: arg.span,
                            });
                        }
                    }
                }
            }

            Some(sig.return_type.clone())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_call(
    module: &str,
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(SemanticError {
            message: format!("Função pura 'fn' não pode chamar '{}:{}'", module, action),
            span,
        });
        return None;
    }

    // Valida argumentos internos
    for arg in args {
        match arg {
            CallArg::Expr(e) => {
                infer_expr(e, symbols, locals, fn_ctx, errors);
            }
            CallArg::Interpolated(parts) => {
                for p in parts {
                    infer_expr(p, symbols, locals, fn_ctx, errors);
                }
            }
        }
    }

    if module != "console" {
        errors.push(SemanticError {
            message: format!("Módulo desconhecido '{}'", module),
            span,
        });
        return None;
    }

    match action {
        "print" | "printLine" => {
            if expect_value {
                errors.push(SemanticError {
                    message: format!(
                        "Ação 'console:{}' não retorna valor e não pode ser usada em expressão",
                        action
                    ),
                    span,
                });
            }
            None
        }
        "read" => Some(VarType::Text),
        "readNum" => Some(VarType::Num),
        "readChar" | "readKey" => Some(VarType::Char),
        "readBool" => Some(VarType::Bool),
        _ => {
            errors.push(SemanticError {
                message: format!("Ação desconhecida 'console:{}'", action),
                span,
            });
            None
        }
    }
}
