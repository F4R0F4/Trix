use std::collections::{HashMap, HashSet};
use crate::lexer::Span;
use crate::parser::ast::*;
use crate::semantic::symbols::{
    is_primitive_map_key, ExternModuleInfo, SemanticError, StructInfo, SymbolTable, MAP_KEY_HINT,
};

const JSON_MAP_KEY_HINT: &str =
    "JSON aceita apenas chaves 'text'; converta ou use map<text, V> com json:stringify/json:parse.";

#[derive(Debug, Clone)]
struct LocalVarInfo {
    var_type: VarType,
    mutable: bool,
    kind: &'static str,
}

fn conversion_hint(expected: &VarType, actual: &VarType) -> Option<&'static str> {
    match (expected, actual) {
        (VarType::Text, VarType::Num | VarType::Bool | VarType::Char) => {
            Some("Use convert:toText(valor) para converter explicitamente para 'text'.")
        }
        (VarType::Num, VarType::Text | VarType::Bool) => {
            Some("Use convert:toNum(valor) para converter explicitamente para 'num'.")
        }
        (VarType::Bool, VarType::Num | VarType::Text) => {
            Some("Use convert:toBool(valor) para converter explicitamente para 'bool'.")
        }
        (VarType::Num, VarType::Char) => Some(
            "Converta 'char' para 'text' com convert:toText(valor) e depois use convert:toNum(...).",
        ),
        (VarType::Bool, VarType::Char) => Some(
            "Converta 'char' para 'text' com convert:toText(valor) e depois use convert:toBool(...).",
        ),
        (VarType::Char, VarType::Num | VarType::Bool) => {
            Some("Use convert:toText(valor) se precisar representar o valor como 'text'.")
        }
        (VarType::Char, VarType::Text) => Some(
            "Trix trata 'char' e 'text' como tipos distintos; declare a variável como 'text' ou leia com console:readChar()/console:readKey().",
        ),
        _ => None,
    }
}

fn push_type_mismatch(
    errors: &mut Vec<SemanticError>,
    span: Span,
    message: String,
    expected: &VarType,
    actual: &VarType,
) {
    let mut err = SemanticError::new("E031", span, message);
    if let Some(hint) = conversion_hint(expected, actual) {
        err = err.with_hint(hint);
    }
    errors.push(err);
}

pub fn check_program(
    program: &Program,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
) -> Result<HashMap<(usize, usize), VarType>, Vec<SemanticError>> {
    check_program_for_target(program, symbols, let_targets, crate::Target::Node)
}

pub fn check_program_for_target(
    program: &Program,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    target: crate::Target,
) -> Result<HashMap<(usize, usize), VarType>, Vec<SemanticError>> {
    let mut errors = Vec::new();
    let mut json_parse_types: HashMap<(usize, usize), VarType> = HashMap::new();

    for item in &program.items {
        match item {
            TopLevelItem::VarsBlock(_)
            | TopLevelItem::StructDef(_)
            | TopLevelItem::ExternBlock(_)
            | TopLevelItem::Import { .. } => {}
            TopLevelItem::FnDef(f) => {
                let mut locals: HashMap<String, LocalVarInfo> = HashMap::new();
                for param in &f.params {
                    let collides_local = locals.contains_key(&param.name);
                    if collides_local {
                        errors.push(SemanticError::new("E030", param.span, format!(
                                "Parâmetro '{}' já declarado na função '{}'",
                                param.name, f.name
                            )));
                    }
                    if !collides_local {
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
                        &mut json_parse_types,
                        &mut errors,
                    );
                }
                if !stmts_always_return(&f.body) {
                    errors.push(
                        SemanticError::new(
                            "E036",
                            f.span,
                            format!(
                                "Função '{}' deve retornar um valor do tipo {:?} em todos os caminhos de execução",
                                f.name, f.return_type
                            ),
                        )
                        .with_hint("Adicione 'return <expr>' em todos os caminhos (inclusive após 'if' sem 'else')."),
                    );
                }
            }
            TopLevelItem::Block(block) => {
                let mut locals: HashMap<String, LocalVarInfo> = HashMap::new();
                for param in &block.params {
                    let collides_global = symbols.vars.contains_key(&param.name);
                    let collides_local = locals.contains_key(&param.name);
                    if collides_global {
                        errors.push(SemanticError::new("E030", param.span, format!(
                                "Parâmetro '{}' do bloco '{}' não pode ter o mesmo nome de uma variável global",
                                param.name, block.name
                            )));
                    }
                    if collides_local {
                        errors.push(SemanticError::new("E030", param.span, format!(
                                "Parâmetro '{}' já declarado no bloco '{}'",
                                param.name, block.name
                            )));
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
                        &mut json_parse_types,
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
                    &mut json_parse_types,
                    &mut errors,
                )
            }
        }
    }

    check_target_program(program, target, &mut errors);

    if errors.is_empty() {
        Ok(json_parse_types)
    } else {
        Err(errors)
    }
}

fn check_target_program(
    program: &Program,
    target: crate::Target,
    errors: &mut Vec<SemanticError>,
) {
    for item in &program.items {
        match item {
            TopLevelItem::VarsBlock(_)
            | TopLevelItem::StructDef(_)
            | TopLevelItem::ExternBlock(_)
            | TopLevelItem::Import { .. } => {}
            TopLevelItem::FnDef(f) => {
                for stmt in &f.body {
                    check_target_stmt(stmt, target, errors);
                }
            }
            TopLevelItem::Block(block) => {
                for stmt in &block.body {
                    check_target_stmt(stmt, target, errors);
                }
            }
            TopLevelItem::Stmt(stmt) => check_target_stmt(stmt, target, errors),
        }
    }
}

fn check_target_call(
    module: &str,
    action: &str,
    span: Span,
    target: crate::Target,
    errors: &mut Vec<SemanticError>,
) {
    match target {
        crate::Target::Web => {
            if module == "file" {
                errors.push(
                    SemanticError::new(
                        "E039",
                        span,
                        format!("Módulo 'file:{action}' não é suportado no alvo '--target=web'"),
                    )
                    .with_hint("O módulo 'file:' requer '--target=node'; no navegador, use 'http:' ou estado em memória."),
                );
            } else if module == "console"
                && matches!(
                    action,
                    "read" | "readNum" | "readChar" | "readBool" | "readKey"
                )
            {
                errors.push(
                    SemanticError::new(
                        "E039",
                        span,
                        format!("Ação 'console:{action}' não é suportada no alvo '--target=web'"),
                    )
                    .with_hint("Leitura de terminal ('console:read*') requer '--target=node'; no navegador, passe dados pelo DOM para as funções exportadas."),
                );
            }
        }
        crate::Target::Node => {
            if module == "dom" {
                errors.push(
                    SemanticError::new(
                        "E039",
                        span,
                        format!("Ação 'dom:{action}' requer '--target=web'"),
                    )
                    .with_hint("O módulo 'dom:' manipula o DOM do navegador/WebView; compile com '--target=web', 'trix dev' ou 'trix desktop'."),
                );
            }
        }
    }
}

fn check_target_stmt(stmt: &Stmt, target: crate::Target, errors: &mut Vec<SemanticError>) {
    match stmt {
        Stmt::LocalVars { .. } | Stmt::Kill { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Attribute { value, .. } => check_target_expr(value, target, errors),
        Stmt::AttributeIndex { index, value, .. } => {
            check_target_expr(index, target, errors);
            check_target_expr(value, target, errors);
        }
        Stmt::AttributePath { steps, value, .. } => {
            for step in steps {
                if let AccessStep::Index(idx) = step {
                    check_target_expr(idx, target, errors);
                }
            }
            check_target_expr(value, target, errors);
        }
        Stmt::LetFormula { expr, .. } => check_target_expr(expr, target, errors),
        Stmt::Load { args, .. } => {
            for arg in args {
                check_target_expr(arg, target, errors);
            }
        }
        Stmt::Call {
            module,
            action,
            args,
            span,
        } => {
            check_target_call(module, action, *span, target, errors);
            for arg in args {
                check_target_call_arg(arg, target, errors);
            }
        }
        Stmt::Pipe { steps, .. } => {
            for step in steps {
                check_target_stmt(step, target, errors);
            }
        }
        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            check_target_condition(condition, target, errors);
            for s in then_body {
                check_target_stmt(s, target, errors);
            }
            if let Some(else_stmts) = else_body {
                for s in else_stmts {
                    check_target_stmt(s, target, errors);
                }
            }
        }
        Stmt::While {
            condition, body, ..
        } => {
            check_target_condition(condition, target, errors);
            for s in body {
                check_target_stmt(s, target, errors);
            }
        }
        Stmt::For { source, body, .. } => {
            match source {
                ForSource::Range { start, end } => {
                    check_target_expr(start, target, errors);
                    check_target_expr(end, target, errors);
                }
                ForSource::Iterable(expr) => check_target_expr(expr, target, errors),
            }
            for s in body {
                check_target_stmt(s, target, errors);
            }
        }
        Stmt::Return { value, .. } | Stmt::Throw { value, .. } => {
            check_target_expr(value, target, errors);
        }
        Stmt::TryCatch {
            try_body,
            catch_body,
            ..
        } => {
            for s in try_body {
                check_target_stmt(s, target, errors);
            }
            for s in catch_body {
                check_target_stmt(s, target, errors);
            }
        }
    }
}

fn check_target_condition(cond: &Condition, target: crate::Target, errors: &mut Vec<SemanticError>) {
    match cond {
        Condition::Expr(e) => check_target_expr(e, target, errors),
        Condition::Distributed { value, .. } => check_target_expr(value, target, errors),
    }
}

fn check_target_call_arg(arg: &CallArg, target: crate::Target, errors: &mut Vec<SemanticError>) {
    match arg {
        CallArg::Expr(e) => check_target_expr(e, target, errors),
        CallArg::Interpolated(parts) => {
            for p in parts {
                check_target_expr(p, target, errors);
            }
        }
    }
}

fn check_target_expr(expr: &Expr, target: crate::Target, errors: &mut Vec<SemanticError>) {
    match &expr.kind {
        ExprKind::Number(_) | ExprKind::StringLit(_) | ExprKind::Bool(_) | ExprKind::Ident(_) => {}
        ExprKind::Unary { expr: inner, .. } => check_target_expr(inner, target, errors),
        ExprKind::Binary { left, right, .. } => {
            check_target_expr(left, target, errors);
            check_target_expr(right, target, errors);
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            check_target_call(module, action, expr.span, target, errors);
            for arg in args {
                check_target_call_arg(arg, target, errors);
            }
        }
        ExprKind::FnCall { args, .. } | ExprKind::ListLit(args) => {
            for arg in args {
                check_target_expr(arg, target, errors);
            }
        }
        ExprKind::MapLit(entries) => {
            for (k, v) in entries {
                check_target_expr(k, target, errors);
                check_target_expr(v, target, errors);
            }
        }
        ExprKind::Index { target: tgt, index } => {
            check_target_expr(tgt, target, errors);
            check_target_expr(index, target, errors);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, val) in fields {
                check_target_expr(val, target, errors);
            }
        }
        ExprKind::FieldAccess { target: tgt, .. } => check_target_expr(tgt, target, errors),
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
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) {
    match stmt {
        Stmt::LocalVars { decls, span } => {
            if !in_block || in_nested_scope {
                errors.push(
                    SemanticError::new(
                        "E033",
                        *span,
                        "Bloco 'vars(...)' local só pode ser declarado diretamente no corpo de um bloco",
                    )
                    .with_hint("Mova 'vars(...)' para o topo ou diretamente para o corpo do bloco/'fn', fora de 'if'/'while'/'for'/'try'/'catch'."),
                );
                return;
            }

            for decl in decls {
                let type_valid =
                    validate_struct_type_exists(&decl.var_type, decl.span, symbols, errors);
                for name in &decl.names {
                    let collides_global = fn_ctx.is_none() && symbols.vars.contains_key(name);
                    let prev_local = locals.get(name).map(|v| v.kind);
                    if collides_global {
                        errors.push(SemanticError::new("E030", decl.span, format!(
                                "Variável local '{}' não pode ter o mesmo nome de uma variável global",
                                name
                            )));
                    }
                    if let Some(kind) = prev_local {
                        errors.push(SemanticError::new("E030", decl.span, format!(
                                "Variável local '{}' já declarada como {} neste bloco",
                                name, kind
                            )));
                    }
                    if type_valid && !collides_global && prev_local.is_none() {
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
                    errors.push(SemanticError::new("E032", *span, format!(
                            "Não é permitido usar 'attribute:{}' porque '{}' é {} somente-leitura",
                            target, target, info.kind
                        )));
                    return;
                }
                if let Some(val_ty) = infer_expr(
                    value,
                    Some(&info.var_type),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    false,
                    json_parse_types,
                    errors,
                ) {
                    if val_ty != info.var_type {
                        push_type_mismatch(
                            errors,
                            value.span,
                            format!(
                                "Tipo incompatível em 'attribute:{}': esperado {:?}, recebido {:?}",
                                target, info.var_type, val_ty
                            ),
                            &info.var_type,
                            &val_ty,
                        );
                    }
                }
                return;
            }

            if fn_ctx.is_some() {
                if symbols.vars.contains_key(target) {
                    errors.push(
                        SemanticError::new(
                            "E034",
                            *span,
                            format!(
                                "Função pura 'fn' não pode modificar a variável global '{}'",
                                target
                            ),
                        )
                        .with_hint("Passe o valor como parâmetro e retorne o novo resultado, ou mova a mutação para um bloco."),
                    );
                } else {
                    errors.push(SemanticError::new("E030", *span, format!("Variável '{}' não declarada", target)));
                }
                return;
            }

            let Some(var) = symbols.vars.get(target) else {
                errors.push(SemanticError::new("E030", *span, format!("Variável '{}' não declarada em vars(...)", target)));
                return;
            };

            if let_targets.contains(target) {
                errors.push(
                    SemanticError::new(
                        "E032",
                        *span,
                        format!(
                            "Não é permitido usar 'attribute:{}' porque '{}' é alvo de uma fórmula 'let'",
                            target, target
                        ),
                    )
                    .with_hint("Alvos de 'let' são somente-leitura; atualize as variáveis das quais a fórmula depende."),
                );
            }

            if let Some(val_ty) = infer_expr(
                value,
                Some(&var.var_type),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if val_ty != var.var_type {
                    push_type_mismatch(
                        errors,
                        value.span,
                        format!(
                            "Tipo incompatível em 'attribute:{}': esperado {:?}, recebido {:?}",
                            target, var.var_type, val_ty
                        ),
                        &var.var_type,
                        &val_ty,
                    );
                }
            }
        }

        Stmt::AttributeIndex {
            target,
            index,
            value,
            span,
        } => {
            let Some(target_ty) = check_mutable_target(
                target,
                *span,
                &format!("attribute:{}[...]", target),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                errors,
            ) else {
                return;
            };

            let (expected_idx_ty, elem_ty, container_label) = match target_ty {
                VarType::List(elem) => (VarType::Num, *elem, "lista"),
                VarType::Map(k, v) => (*k, *v, "mapa"),
                other => {
                    errors.push(SemanticError::new(
                        "E031",
                        *span,
                        format!(
                            "Indexação em 'attribute:{}[...]' exige uma lista ou mapa, recebido {:?}",
                            target, other
                        ),
                    ));
                    return;
                }
            };

            if let Some(idx_ty) = infer_expr(
                index,
                Some(&expected_idx_ty),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if idx_ty != expected_idx_ty {
                    push_type_mismatch(
                        errors,
                        index.span,
                        format!(
                            "Índice de {} em 'attribute:{}[...]' deve ser {:?}, recebido {:?}",
                            container_label, target, expected_idx_ty, idx_ty
                        ),
                        &expected_idx_ty,
                        &idx_ty,
                    );
                }
            }

            if let Some(val_ty) = infer_expr(
                value,
                Some(&elem_ty),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if val_ty != elem_ty {
                    push_type_mismatch(
                        errors,
                        value.span,
                        format!(
                            "Tipo incompatível em 'attribute:{}[...]': esperado {:?}, recebido {:?}",
                            target, elem_ty, val_ty
                        ),
                        &elem_ty,
                        &val_ty,
                    );
                }
            }
        }

        Stmt::AttributePath {
            target,
            steps,
            value,
            span,
        } => {
            let context = format!("attribute:{}", target);
            let Some(mut current_ty) = check_mutable_target(
                target,
                *span,
                &context,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                errors,
            ) else {
                return;
            };

            for step in steps {
                match step {
                    AccessStep::Field(field) => {
                        let VarType::Struct(struct_name) = current_ty else {
                            errors.push(SemanticError::new("E031", *span, format!(
                                    "Acesso a campo '.{}' em 'attribute:{}' exige uma struct, recebido {:?}",
                                    field, target, current_ty
                                )));
                            return;
                        };
                        let Some(info) = symbols.structs.get(&struct_name) else {
                            return;
                        };
                        let Some(field_ty) = info.field_map.get(field) else {
                            errors.push(SemanticError::new("E038", *span, format!(
                                    "Struct '{}' não possui o campo '{}'",
                                    struct_name, field
                                )));
                            return;
                        };
                        current_ty = field_ty.clone();
                    }
                    AccessStep::Index(idx_expr) => {
                        let (expected_idx_ty, next_ty, container_label) = match current_ty {
                            VarType::List(inner) => (VarType::Num, *inner, "lista"),
                            VarType::Map(k, v) => (*k, *v, "mapa"),
                            other => {
                                errors.push(SemanticError::new(
                                    "E031",
                                    *span,
                                    format!(
                                        "Indexação em 'attribute:{}' exige uma lista ou mapa, recebido {:?}",
                                        target, other
                                    ),
                                ));
                                return;
                            }
                        };
                        if let Some(idx_ty) = infer_expr(
                            idx_expr,
                            Some(&expected_idx_ty),
                            symbols,
                            let_targets,
                            locals,
                            fn_ctx,
                            false,
                            json_parse_types,
                            errors,
                        ) {
                            if idx_ty != expected_idx_ty {
                                push_type_mismatch(
                                    errors,
                                    idx_expr.span,
                                    format!(
                                        "Índice de {} em 'attribute:{}' deve ser {:?}, recebido {:?}",
                                        container_label, target, expected_idx_ty, idx_ty
                                    ),
                                    &expected_idx_ty,
                                    &idx_ty,
                                );
                            }
                        }
                        current_ty = next_ty;
                    }
                }
            }

            if let Some(val_ty) = infer_expr(
                value,
                Some(&current_ty),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if val_ty != current_ty {
                    push_type_mismatch(
                        errors,
                        value.span,
                        format!(
                            "Tipo incompatível em 'attribute:{}': esperado {:?}, recebido {:?}",
                            target, current_ty, val_ty
                        ),
                        &current_ty,
                        &val_ty,
                    );
                }
            }
        }

        Stmt::LetFormula { expr, target, span } => {
            if fn_ctx.is_some() {
                errors.push(
                    SemanticError::new(
                        "E034",
                        *span,
                        "Função pura 'fn' não pode declarar fórmulas 'let'",
                    )
                    .with_hint("Declare fórmulas 'let' no nível superior ou em blocos; em 'fn' use 'vars(...)' locais e 'return'."),
                );
                return;
            }

            if let Some(info) = locals.get(target) {
                errors.push(
                    SemanticError::new(
                        "E033",
                        *span,
                        format!(
                            "Não é permitido usar {} '{}' como destino de uma fórmula 'let'",
                            info.kind, target
                        ),
                    )
                    .with_hint("Fórmulas 'let' só podem ter variáveis globais de 'vars(...)' como destino."),
                );
                return;
            }

            check_no_locals_in_expr(expr, locals, errors);

            let Some(var) = symbols.vars.get(target) else {
                errors.push(SemanticError::new("E030", *span, format!(
                        "Variável de destino '{}' não declarada em vars(...)",
                        target
                    )));
                return;
            };

            if let Some(expr_ty) = infer_expr(
                expr,
                Some(&var.var_type),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                true,
                json_parse_types,
                errors,
            ) {
                if expr_ty != var.var_type {
                    push_type_mismatch(
                        errors,
                        expr.span,
                        format!(
                            "Tipo incompatível em 'let (... = {})': esperado {:?}, recebido {:?}",
                            target, var.var_type, expr_ty
                        ),
                        &var.var_type,
                        &expr_ty,
                    );
                }
            }
        }

        Stmt::Load { target, args, span } => {
            if fn_ctx.is_some() {
                errors.push(
                    SemanticError::new(
                        "E034",
                        *span,
                        format!("Função pura 'fn' não pode usar 'load:{}'", target),
                    )
                    .with_hint("Mova 'load:' para um bloco; funções 'fn' são estritamente puras e síncronas."),
                );
                return;
            }

            let Some(param_types) = symbols.blocks.get(target) else {
                errors.push(SemanticError::new("E030", *span, format!("Bloco '{}' não declarado", target)));
                return;
            };

            if args.len() != param_types.len() {
                errors.push(SemanticError::new("E037", *span, format!(
                        "Bloco '{}' espera {} argumento(s), mas recebeu {}",
                        target,
                        param_types.len(),
                        args.len()
                    )));
            }

            for (i, arg) in args.iter().enumerate() {
                if let Some(arg_ty) = infer_expr(
                    arg,
                    param_types.get(i),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    false,
                    json_parse_types,
                    errors,
                ) {
                    if let Some(expected_ty) = param_types.get(i) {
                        if arg_ty != *expected_ty {
                            push_type_mismatch(
                                errors,
                                arg.span,
                                format!(
                                    "Tipo incompatível no argumento {} de 'load:{}': esperado {:?}, recebido {:?}",
                                    i + 1,
                                    target,
                                    expected_ty,
                                    arg_ty
                                ),
                                expected_ty,
                                &arg_ty,
                            );
                        }
                    }
                }
            }
        }

        Stmt::Kill { target, span } => {
            if fn_ctx.is_some() {
                errors.push(
                    SemanticError::new(
                        "E034",
                        *span,
                        format!("Função pura 'fn' não pode usar 'kill:{}'", target),
                    )
                    .with_hint("Mova 'kill:' para um bloco; funções 'fn' são estritamente puras e síncronas."),
                );
                return;
            }
            if !symbols.blocks.contains_key(target) {
                errors.push(SemanticError::new("E030", *span, format!("Bloco '{}' não declarado", target)));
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
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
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
                    json_parse_types,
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
            check_condition(
                condition,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                json_parse_types,
                errors,
            );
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
                    json_parse_types,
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
                        json_parse_types,
                        errors,
                    );
                }
            }
        }

        Stmt::While {
            condition, body, ..
        } => {
            check_condition(
                condition,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                json_parse_types,
                errors,
            );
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
                    json_parse_types,
                    errors,
                );
            }
        }

        Stmt::For {
            var,
            source,
            body,
            span,
        } => {
            let elem_type = match source {
                ForSource::Range { start, end } => {
                    if let Some(st) = infer_expr(
                        start,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        false,
                        json_parse_types,
                        errors,
                    ) {
                        if st != VarType::Num {
                            push_type_mismatch(
                                errors,
                                start.span,
                                format!(
                                    "Início do intervalo em 'for' deve ser Num, recebido {:?}",
                                    st
                                ),
                                &VarType::Num,
                                &st,
                            );
                        }
                    }
                    if let Some(et) = infer_expr(
                        end,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        false,
                        json_parse_types,
                        errors,
                    ) {
                        if et != VarType::Num {
                            push_type_mismatch(
                                errors,
                                end.span,
                                format!(
                                    "Fim do intervalo em 'for' deve ser Num, recebido {:?}",
                                    et
                                ),
                                &VarType::Num,
                                &et,
                            );
                        }
                    }
                    Some(VarType::Num)
                }
                ForSource::Iterable(expr) => {
                    match infer_expr(
                        expr,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        false,
                        json_parse_types,
                        errors,
                    ) {
                        Some(VarType::List(inner)) => Some(*inner),
                        Some(other) => {
                            errors.push(SemanticError::new("E031", expr.span, format!(
                                    "Iteração 'for' exige uma lista (list<T>) ou intervalo numérico, recebido {:?}",
                                    other
                                )));
                            None
                        }
                        None => None,
                    }
                }
            };

            let collides_global = fn_ctx.is_none() && symbols.vars.contains_key(var);
            let prev_local = locals.get(var).map(|v| v.kind);
            if collides_global {
                errors.push(SemanticError::new("E030", *span, format!(
                        "Variável de iteração '{}' do 'for' não pode ter o mesmo nome de uma variável global",
                        var
                    )));
            }
            if let Some(kind) = prev_local {
                errors.push(SemanticError::new("E030", *span, format!(
                        "Variável de iteração '{}' do 'for' colide com {} já declarada no escopo",
                        var, kind
                    )));
            }

            let inserted = if !collides_global && prev_local.is_none() {
                if let Some(vt) = elem_type {
                    locals.insert(
                        var.clone(),
                        LocalVarInfo {
                            var_type: vt,
                            mutable: false,
                            kind: "variável de iteração de 'for'",
                        },
                    );
                    true
                } else {
                    false
                }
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
                    json_parse_types,
                    errors,
                );
            }
            if inserted {
                locals.remove(var);
            }
        }

        Stmt::Break { span } => {
            if loop_depth == 0 {
                errors.push(SemanticError::new("E036", *span, "'break' só pode ser usado dentro de um loop ('while' ou 'for')"
                        .to_string()));
            }
        }

        Stmt::Continue { span } => {
            if loop_depth == 0 {
                errors.push(SemanticError::new("E036", *span, "'continue' só pode ser usado dentro de um loop ('while' ou 'for')"
                        .to_string()));
            }
        }

        Stmt::Return { value, span } => {
            let Some(expected) = fn_ctx else {
                errors.push(SemanticError::new("E036", *span, "'return' só pode ser usado dentro de 'fn'".to_string()));
                return;
            };
            if let Some(val_ty) = infer_expr(
                value,
                Some(expected),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if val_ty != *expected {
                    push_type_mismatch(
                        errors,
                        value.span,
                        format!(
                            "Tipo de retorno incompatível: esperado {:?}, recebido {:?}",
                            expected, val_ty
                        ),
                        expected,
                        &val_ty,
                    );
                }
            }
        }

        Stmt::Throw { value, .. } => {
            if let Some(val_ty) = infer_expr(
                value,
                Some(&VarType::Text),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if val_ty != VarType::Text {
                    push_type_mismatch(
                        errors,
                        value.span,
                        format!(
                            "'throw' exige uma expressão do tipo Text, recebido {:?}",
                            val_ty
                        ),
                        &VarType::Text,
                        &val_ty,
                    );
                }
            }
        }

        Stmt::TryCatch {
            try_body,
            err_var,
            catch_body,
            span,
        } => {
            for s in try_body {
                check_stmt(
                    s,
                    symbols,
                    let_targets,
                    loop_depth,
                    in_block,
                    true,
                    fn_ctx,
                    locals,
                    json_parse_types,
                    errors,
                );
            }

            let collides_global = fn_ctx.is_none() && symbols.vars.contains_key(err_var);
            let prev_local = locals.get(err_var).map(|v| v.kind);
            if collides_global {
                errors.push(SemanticError::new("E030", *span, format!(
                        "Variável de erro '{}' do 'catch' não pode ter o mesmo nome de uma variável global",
                        err_var
                    )));
            }
            if let Some(kind) = prev_local {
                errors.push(SemanticError::new("E030", *span, format!(
                        "Variável de erro '{}' do 'catch' colide com {} já declarada no escopo",
                        err_var, kind
                    )));
            }

            let inserted = if !collides_global && prev_local.is_none() {
                locals.insert(
                    err_var.clone(),
                    LocalVarInfo {
                        var_type: VarType::Text,
                        mutable: false,
                        kind: "variável de erro do 'catch'",
                    },
                );
                true
            } else {
                false
            };

            for s in catch_body {
                check_stmt(
                    s,
                    symbols,
                    let_targets,
                    loop_depth,
                    in_block,
                    true,
                    fn_ctx,
                    locals,
                    json_parse_types,
                    errors,
                );
            }

            if inserted {
                locals.remove(err_var);
            }
        }
    }
}

fn stmts_always_return(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_always_return)
}

fn stmt_always_return(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } | Stmt::Throw { .. } => true,
        Stmt::TryCatch {
            try_body,
            catch_body,
            ..
        } => stmts_always_return(try_body) && stmts_always_return(catch_body),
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
                errors.push(
                    SemanticError::new(
                        "E034",
                        expr.span,
                        format!(
                            "Fórmula 'let' não pode referenciar {} '{}' do escopo local",
                            info.kind, name
                        ),
                    )
                    .with_hint("Fórmulas 'let' só podem depender de variáveis globais declaradas em 'vars(...)'."),
                );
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
        ExprKind::ListLit(elems) => {
            for elem in elems {
                check_no_locals_in_expr(elem, locals, errors);
            }
        }
        ExprKind::MapLit(entries) => {
            for (k, v) in entries {
                check_no_locals_in_expr(k, locals, errors);
                check_no_locals_in_expr(v, locals, errors);
            }
        }
        ExprKind::Index { target, index } => {
            check_no_locals_in_expr(target, locals, errors);
            check_no_locals_in_expr(index, locals, errors);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, val) in fields {
                check_no_locals_in_expr(val, locals, errors);
            }
        }
        ExprKind::FieldAccess { target, .. } => {
            check_no_locals_in_expr(target, locals, errors);
        }
        ExprKind::Number(_) | ExprKind::StringLit(_) | ExprKind::Bool(_) => {}
    }
}

fn validate_struct_type_exists(
    ty: &VarType,
    span: Span,
    symbols: &SymbolTable,
    errors: &mut Vec<SemanticError>,
) -> bool {
    match ty {
        VarType::Struct(name) => {
            if symbols.structs.contains_key(name) {
                true
            } else {
                errors.push(SemanticError::new("E030", span, format!("Struct '{}' não declarada", name)));
                false
            }
        }
        VarType::List(inner) => validate_struct_type_exists(inner, span, symbols, errors),
        VarType::Map(key, val) => {
            let key_ok = if is_primitive_map_key(key) {
                true
            } else {
                errors.push(
                    SemanticError::new(
                        "E031",
                        span,
                        format!("Chave de map<K, V> deve ser tipo primitivo, recebido {:?}", key),
                    )
                    .with_hint(MAP_KEY_HINT),
                );
                false
            };
            let val_ok = validate_struct_type_exists(val, span, symbols, errors);
            key_ok && val_ok
        }
        VarType::Num | VarType::Text | VarType::Char | VarType::Bool => true,
    }
}

fn validate_json_type(
    ty: &VarType,
    span: Span,
    structs: &HashMap<String, StructInfo>,
    visiting: &mut HashSet<String>,
    errors: &mut Vec<SemanticError>,
) -> bool {
    match ty {
        VarType::Num | VarType::Text | VarType::Char | VarType::Bool => true,
        VarType::List(inner) => validate_json_type(inner, span, structs, visiting, errors),
        VarType::Map(key, val) => {
            let key_ok = if **key == VarType::Text {
                true
            } else {
                errors.push(
                    SemanticError::new(
                        "E031",
                        span,
                        format!(
                            "Tipo de chave inválido para JSON: map<{:?}, ...>",
                            key
                        ),
                    )
                    .with_hint(JSON_MAP_KEY_HINT),
                );
                false
            };
            let val_ok = validate_json_type(val, span, structs, visiting, errors);
            key_ok && val_ok
        }
        VarType::Struct(name) => {
            if !visiting.insert(name.clone()) {
                return true;
            }
            let mut ok = true;
            if let Some(info) = structs.get(name) {
                for (_, field_ty) in &info.fields {
                    if !validate_json_type(field_ty, span, structs, visiting, errors) {
                        ok = false;
                    }
                }
            }
            visiting.remove(name);
            ok
        }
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

#[allow(clippy::too_many_arguments)]
fn check_mutable_target(
    target: &str,
    span: Span,
    context: &str,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    if let Some(info) = locals.get(target) {
        if !info.mutable {
            errors.push(SemanticError::new("E032", span, format!(
                    "Não é permitido usar '{}' porque '{}' é {} somente-leitura",
                    context, target, info.kind
                )));
            return None;
        }
        return Some(info.var_type.clone());
    }

    if fn_ctx.is_some() {
        if symbols.vars.contains_key(target) {
            errors.push(
                SemanticError::new(
                    "E034",
                    span,
                    format!(
                        "Função pura 'fn' não pode modificar a variável global '{}' via '{}'",
                        target, context
                    ),
                )
                .with_hint("Funções 'fn' não podem mutar estado global; use uma variável local ou mova a operação para um bloco."),
            );
        } else {
            errors.push(SemanticError::new("E030", span, format!("Variável '{}' não declarada", target)));
        }
        return None;
    }

    let Some(var) = symbols.vars.get(target) else {
        errors.push(SemanticError::new("E030", span, format!("Variável '{}' não declarada em vars(...)", target)));
        return None;
    };

    if let_targets.contains(target) {
        errors.push(SemanticError::new("E032", span, format!(
                "Não é permitido usar '{}' porque '{}' é alvo de uma fórmula 'let'",
                context, target
            )));
        return None;
    }

    Some(var.var_type.clone())
}

fn check_condition(
    cond: &Condition,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) {
    match cond {
        Condition::Expr(expr) => {
            if let Some(ty) = infer_expr(
                expr,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            ) {
                if ty != VarType::Bool {
                    push_type_mismatch(
                        errors,
                        expr.span,
                        format!("Condição do 'if'/'while' deve ser Bool, recebido {:?}", ty),
                        &VarType::Bool,
                        &ty,
                    );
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
            let val_ty = infer_expr(
                value,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                false,
                json_parse_types,
                errors,
            );

            if left_ty.is_none() {
                let err = if pure_fn && symbols.vars.contains_key(left) {
                    SemanticError::new(
                        "E034",
                        *span,
                        format!("Função pura 'fn' não pode ler a variável global '{}'", left),
                    )
                    .with_hint("Passe o valor como parâmetro para a função 'fn'.")
                } else {
                    SemanticError::new("E030", *span, format!("Variável '{}' não declarada", left))
                };
                errors.push(err);
            }
            if right_ty.is_none() {
                let err = if pure_fn && symbols.vars.contains_key(right) {
                    SemanticError::new(
                        "E034",
                        *span,
                        format!("Função pura 'fn' não pode ler a variável global '{}'", right),
                    )
                    .with_hint("Passe o valor como parâmetro para a função 'fn'.")
                } else {
                    SemanticError::new("E030", *span, format!("Variável '{}' não declarada", right))
                };
                errors.push(err);
            }

            if let (Some(lt), Some(rt), Some(vt)) = (left_ty, right_ty, val_ty) {
                let is_order_op = matches!(
                    op,
                    CompareOp::Lt | CompareOp::LtEq | CompareOp::Gt | CompareOp::GtEq
                );
                if is_order_op && (lt != VarType::Num || rt != VarType::Num || vt != VarType::Num) {
                    errors.push(SemanticError::new("E031", *span, "Operadores de ordem (<, <=, >, >=) exigem tipo Num".to_string()));
                } else if lt != vt || rt != vt {
                    errors.push(SemanticError::new("E031", *span, format!(
                            "Comparação distribuída incompatível: {:?} e {:?} comparados com {:?}",
                            lt, rt, vt
                        )));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn infer_expr(
    expr: &Expr,
    expected: Option<&VarType>,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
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
                    let err = if pure_fn && symbols.vars.contains_key(name) {
                        SemanticError::new(
                            "E034",
                            expr.span,
                            format!("Função pura 'fn' não pode ler a variável global '{}'", name),
                        )
                        .with_hint("Passe o valor como parâmetro para a função 'fn'.")
                    } else {
                        SemanticError::new(
                            "E030",
                            expr.span,
                            format!("Variável '{}' não declarada", name),
                        )
                    };
                    errors.push(err);
                    None
                }
            }
        }
        ExprKind::ListLit(elems) => {
            if elems.is_empty() {
                if let Some(VarType::List(inner)) = expected {
                    return Some(VarType::List(inner.clone()));
                }
                errors.push(
                    SemanticError::new(
                        "E038",
                        expr.span,
                        "Literal de lista vazio '[]' requer tipo esperado no contexto",
                    )
                    .with_hint("Atribua '[]' a uma variável tipada (ex.: 'list<num>') ou passe-o em um contexto com tipo esperado."),
                );
                return None;
            }

            let expected_elem = match expected {
                Some(VarType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            };

            let mut first_ty: Option<VarType> = None;
            let mut valid = true;

            for elem in elems {
                let elem_ty = infer_expr(
                    elem,
                    first_ty.as_ref().or(expected_elem),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                let Some(ty) = elem_ty else {
                    valid = false;
                    continue;
                };
                match &first_ty {
                    None => first_ty = Some(ty),
                    Some(ft) if *ft != ty => {
                        push_type_mismatch(
                            errors,
                            elem.span,
                            format!(
                                "Elementos da lista devem ter o mesmo tipo: esperado {:?}, recebido {:?}",
                                ft, ty
                            ),
                            ft,
                            &ty,
                        );
                        valid = false;
                    }
                    Some(_) => {}
                }
            }

            if valid {
                first_ty.map(|ty| VarType::List(Box::new(ty)))
            } else {
                None
            }
        }
        ExprKind::MapLit(entries) => {
            if entries.is_empty() {
                if let Some(VarType::Map(k, v)) = expected {
                    return Some(VarType::Map(k.clone(), v.clone()));
                }
                errors.push(
                    SemanticError::new(
                        "E038",
                        expr.span,
                        "Literal de mapa vazio 'map()' requer tipo esperado no contexto",
                    )
                    .with_hint("Atribua 'map()' a uma variável tipada (ex.: 'map<text, num>') ou passe-o em um contexto com tipo esperado."),
                );
                return None;
            }

            let (expected_key, expected_val) = match expected {
                Some(VarType::Map(k, v)) => (Some(k.as_ref()), Some(v.as_ref())),
                _ => (None, None),
            };

            let mut first_key_ty: Option<VarType> = None;
            let mut first_val_ty: Option<VarType> = None;
            let mut valid = true;

            for (key_expr, val_expr) in entries {
                let key_ty = infer_expr(
                    key_expr,
                    first_key_ty.as_ref().or(expected_key),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                if let Some(kt) = key_ty {
                    if !is_primitive_map_key(&kt) {
                        errors.push(
                            SemanticError::new(
                                "E031",
                                key_expr.span,
                                format!(
                                    "Chave de mapa deve ser tipo primitivo, recebido {:?}",
                                    kt
                                ),
                            )
                            .with_hint(MAP_KEY_HINT),
                        );
                        valid = false;
                    } else {
                        match &first_key_ty {
                            None => first_key_ty = Some(kt),
                            Some(fk) if *fk != kt => {
                                push_type_mismatch(
                                    errors,
                                    key_expr.span,
                                    format!(
                                        "Chaves do mapa devem ter o mesmo tipo: esperado {:?}, recebido {:?}",
                                        fk, kt
                                    ),
                                    fk,
                                    &kt,
                                );
                                valid = false;
                            }
                            Some(_) => {}
                        }
                    }
                } else {
                    valid = false;
                }

                let val_ty = infer_expr(
                    val_expr,
                    first_val_ty.as_ref().or(expected_val),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                if let Some(vt) = val_ty {
                    match &first_val_ty {
                        None => first_val_ty = Some(vt),
                        Some(fv) if *fv != vt => {
                            push_type_mismatch(
                                errors,
                                val_expr.span,
                                format!(
                                    "Valores do mapa devem ter o mesmo tipo: esperado {:?}, recebido {:?}",
                                    fv, vt
                                ),
                                fv,
                                &vt,
                            );
                            valid = false;
                        }
                        Some(_) => {}
                    }
                } else {
                    valid = false;
                }
            }

            if valid {
                match (first_key_ty, first_val_ty) {
                    (Some(k), Some(v)) => Some(VarType::Map(Box::new(k), Box::new(v))),
                    _ => None,
                }
            } else {
                None
            }
        }
        ExprKind::Index { target, index } => {
            let target_ty = infer_expr(
                target,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            let (expected_idx_ty, result_ty, container_label) = match target_ty {
                Some(VarType::List(inner)) => (VarType::Num, *inner, "lista"),
                Some(VarType::Map(k, v)) => (*k, *v, "mapa"),
                Some(other) => {
                    infer_expr(
                        index,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                    errors.push(SemanticError::new(
                        "E031",
                        target.span,
                        format!("Indexação exige uma lista ou mapa, recebido {:?}", other),
                    ));
                    return None;
                }
                None => return None,
            };
            if let Some(idx_ty) = infer_expr(
                index,
                Some(&expected_idx_ty),
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            ) {
                if idx_ty != expected_idx_ty {
                    push_type_mismatch(
                        errors,
                        index.span,
                        format!(
                            "Índice de {} deve ser {:?}, recebido {:?}",
                            container_label, expected_idx_ty, idx_ty
                        ),
                        &expected_idx_ty,
                        &idx_ty,
                    );
                }
            }
            Some(result_ty)
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => {
            let ty = infer_expr(
                inner,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )?;
            if ty != VarType::Num {
                push_type_mismatch(
                    errors,
                    expr.span,
                    format!("Operador unário '-' exige Num, recebido {:?}", ty),
                    &VarType::Num,
                    &ty,
                );
                return None;
            }
            Some(VarType::Num)
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => {
            let ty = infer_expr(
                inner,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )?;
            if ty != VarType::Bool {
                push_type_mismatch(
                    errors,
                    expr.span,
                    format!("Operador unário 'not' exige Bool, recebido {:?}", ty),
                    &VarType::Bool,
                    &ty,
                );
                return None;
            }
            Some(VarType::Bool)
        }
        ExprKind::Binary { left, op, right } => {
            let lt = infer_expr(
                left,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )?;
            let rt = infer_expr(
                right,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )?;
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                    if lt == VarType::Num && rt == VarType::Num {
                        Some(VarType::Num)
                    } else {
                        let mut err = SemanticError::new(
                            "E031",
                            expr.span,
                            format!(
                                "Operação aritmética {:?} exige Num, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                        );
                        if matches!(op, BinOp::Add) && (lt == VarType::Text || rt == VarType::Text) {
                            err = err.with_hint(
                                "Trix não concatena 'text' com '+'; use interpolação em console:printLine('a' 'b') ou text:join(['a', 'b'], '').",
                            );
                        } else if lt != VarType::Num {
                            if let Some(hint) = conversion_hint(&VarType::Num, &lt) {
                                err = err.with_hint(hint);
                            }
                        } else if rt != VarType::Num {
                            if let Some(hint) = conversion_hint(&VarType::Num, &rt) {
                                err = err.with_hint(hint);
                            }
                        }
                        errors.push(err);
                        None
                    }
                }
                BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                    if lt == VarType::Num && rt == VarType::Num {
                        Some(VarType::Bool)
                    } else {
                        let mut err = SemanticError::new(
                            "E031",
                            expr.span,
                            format!(
                                "Comparação {:?} exige Num, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                        );
                        if let Some(hint) = if lt != VarType::Num {
                            conversion_hint(&VarType::Num, &lt)
                        } else {
                            conversion_hint(&VarType::Num, &rt)
                        } {
                            err = err.with_hint(hint);
                        }
                        errors.push(err);
                        None
                    }
                }
                BinOp::EqEq | BinOp::NotEq => {
                    if lt == rt {
                        Some(VarType::Bool)
                    } else {
                        let mut err = SemanticError::new(
                            "E031",
                            expr.span,
                            format!(
                                "Igualdade {:?} entre tipos incompatíveis: {:?} e {:?}",
                                op, lt, rt
                            ),
                        );
                        if let Some(hint) = conversion_hint(&lt, &rt).or_else(|| conversion_hint(&rt, &lt)) {
                            err = err.with_hint(hint);
                        }
                        errors.push(err);
                        None
                    }
                }
                BinOp::And | BinOp::Or => {
                    if lt == VarType::Bool && rt == VarType::Bool {
                        Some(VarType::Bool)
                    } else {
                        let mut err = SemanticError::new(
                            "E031",
                            expr.span,
                            format!(
                                "Operador lógico {:?} exige Bool, recebido {:?} e {:?}",
                                op, lt, rt
                            ),
                        );
                        if let Some(hint) = if lt != VarType::Bool {
                            conversion_hint(&VarType::Bool, &lt)
                        } else {
                            conversion_hint(&VarType::Bool, &rt)
                        } {
                            err = err.with_hint(hint);
                        }
                        errors.push(err);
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
            module,
            action,
            args,
            expr.span,
            expected,
            symbols,
            let_targets,
            locals,
            fn_ctx,
            in_let,
            json_parse_types,
            errors,
            true,
        ),
        ExprKind::FnCall { name, args } => {
            if symbols.structs.contains_key(name) {
                if args.is_empty() {
                    return Some(VarType::Struct(name.clone()));
                }
                errors.push(SemanticError::new("E038", expr.span, format!(
                        "Construtor da struct '{}' não aceita argumentos posicionais; use '{}(campo = valor)'",
                        name, name
                    )));
                return None;
            }

            let Some(sig) = symbols.functions.get(name) else {
                errors.push(SemanticError::new("E030", expr.span, format!("Função '{}' não declarada", name)));
                return None;
            };

            if args.len() != sig.params.len() {
                errors.push(SemanticError::new("E037", expr.span, format!(
                        "Função '{}' espera {} argumento(s), mas recebeu {}",
                        name,
                        sig.params.len(),
                        args.len()
                    )));
            }

            for (i, arg) in args.iter().enumerate() {
                if let Some(arg_ty) = infer_expr(
                    arg,
                    sig.params.get(i),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    if let Some(expected_ty) = sig.params.get(i) {
                        if arg_ty != *expected_ty {
                            push_type_mismatch(
                                errors,
                                arg.span,
                                format!(
                                    "Tipo incompatível no argumento {} de '{}': esperado {:?}, recebido {:?}",
                                    i + 1,
                                    name,
                                    expected_ty,
                                    arg_ty
                                ),
                                expected_ty,
                                &arg_ty,
                            );
                        }
                    }
                }
            }

            Some(sig.return_type.clone())
        }
        ExprKind::StructLit { name, fields } => {
            let Some(info) = symbols.structs.get(name) else {
                errors.push(SemanticError::new("E030", expr.span, format!("Struct '{}' não declarada", name)));
                return None;
            };

            let mut seen = HashSet::new();
            for (field_name, field_expr) in fields {
                if !seen.insert(field_name.as_str()) {
                    errors.push(SemanticError::new("E038", field_expr.span, format!(
                            "Campo '{}' duplicado na construção da struct '{}'",
                            field_name, name
                        )));
                    continue;
                }
                let Some(expected_ty) = info.field_map.get(field_name) else {
                    errors.push(SemanticError::new("E038", field_expr.span, format!(
                            "Struct '{}' não possui o campo '{}'",
                            name, field_name
                        )));
                    continue;
                };
                if let Some(val_ty) = infer_expr(
                    field_expr,
                    Some(expected_ty),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    if val_ty != *expected_ty {
                        push_type_mismatch(
                            errors,
                            field_expr.span,
                            format!(
                                "Tipo incompatível no campo '{}' de '{}': esperado {:?}, recebido {:?}",
                                field_name, name, expected_ty, val_ty
                            ),
                            expected_ty,
                            &val_ty,
                        );
                    }
                }
            }

            for (req_field, _) in &info.fields {
                if !seen.contains(req_field.as_str()) {
                    errors.push(SemanticError::new("E038", expr.span, format!(
                            "Campo obrigatório '{}' ausente na construção da struct '{}'",
                            req_field, name
                        )));
                }
            }

            Some(VarType::Struct(name.clone()))
        }
        ExprKind::FieldAccess { target, field } => {
            let target_ty = infer_expr(
                target,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )?;
            match target_ty {
                VarType::Struct(struct_name) => {
                    let info = symbols.structs.get(&struct_name)?;
                    match info.field_map.get(field) {
                        Some(field_ty) => Some(field_ty.clone()),
                        None => {
                            errors.push(SemanticError::new("E038", expr.span, format!(
                                    "Struct '{}' não possui o campo '{}'",
                                    struct_name, field
                                )));
                            None
                        }
                    }
                }
                other => {
                    errors.push(SemanticError::new("E031", target.span, format!(
                            "Acesso a campo '.{}' exige uma struct, recebido {:?}",
                            field, other
                        )));
                    None
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_call(
    module: &str,
    action: &str,
    args: &[CallArg],
    span: Span,
    expected: Option<&VarType>,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    match module {
        "list" => {
            return check_list_call(
                action,
                args,
                span,
                expected,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
                expect_value,
            );
        }
        "map" => {
            return check_map_call(
                action,
                args,
                span,
                expected,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
                expect_value,
            );
        }
        "math" => {
            return check_math_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
        "text" => {
            return check_text_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
        "json" => {
            return check_json_call(
                action,
                args,
                span,
                expected,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
        "convert" => {
            return check_convert_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
        "file" => {
            return check_file_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
                expect_value,
            );
        }
        "time" => {
            return check_time_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
                expect_value,
            );
        }
        "http" => {
            return check_http_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
        "dom" => {
            return check_dom_call(
                action,
                args,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
                expect_value,
            );
        }
        _ => {}
    }

    if let Some(ext_mod) = symbols.externs.get(module) {
        return check_extern_call(
            ext_mod,
            module,
            action,
            args,
            span,
            symbols,
            let_targets,
            locals,
            fn_ctx,
            in_let,
            json_parse_types,
            errors,
            expect_value,
        );
    }

    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Função pura 'fn' não pode chamar '{}:{}'", module, action),
            )
            .with_hint("Funções 'fn' só podem chamar módulos puros e síncronos (list, map, math, text, json, convert)."),
        );
        return None;
    }

    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Fórmula 'let' não pode chamar '{}:{}'", module, action),
            )
            .with_hint("Fórmulas 'let' só podem chamar módulos puros e síncronos (list, map, math, text, json, convert)."),
        );
        return None;
    }

    // Valida argumentos internos
    for arg in args {
        match arg {
            CallArg::Expr(e) => {
                infer_expr(
                    e,
                    None,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            }
            CallArg::Interpolated(parts) => {
                for p in parts {
                    infer_expr(
                        p,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
            }
        }
    }

    if module != "console" {
        errors.push(
            SemanticError::new(
                "E037",
                span,
                format!("Módulo desconhecido '{}'", module),
            )
            .with_hint("Módulos disponíveis: console, list, map, math, text, json, convert, file, time, http, dom."),
        );
        return None;
    }

    match action {
        "print" | "printLine" => {
            if expect_value {
                errors.push(SemanticError::new("E031", span, format!(
                        "Ação 'console:{}' não retorna valor e não pode ser usada em expressão",
                        action
                    )));
            }
            None
        }
        "read" => Some(VarType::Text),
        "readNum" => Some(VarType::Num),
        "readChar" | "readKey" => Some(VarType::Char),
        "readBool" => Some(VarType::Bool),
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'console:{}'", action)));
            None
        }
    }
}

fn expect_module_expr_arg<'a>(
    arg: &'a CallArg,
    module: &str,
    action: &str,
    span: Span,
    errors: &mut Vec<SemanticError>,
) -> Option<&'a Expr> {
    match arg {
        CallArg::Expr(e) => Some(e),
        CallArg::Interpolated(_) => {
            errors.push(
                SemanticError::new(
                    "E031",
                    span,
                    format!(
                        "Ação '{}:{}' não aceita string interpolada",
                        module, action
                    ),
                )
                .with_hint("Passe uma única expressão ou string simples '...' sem interpolação."),
            );
            None
        }
    }
}

fn expect_list_expr_arg<'a>(
    arg: &'a CallArg,
    action: &str,
    span: Span,
    errors: &mut Vec<SemanticError>,
) -> Option<&'a Expr> {
    expect_module_expr_arg(arg, "list", action, span, errors)
}

#[allow(clippy::too_many_arguments)]
fn check_typed_arg(
    arg: &CallArg,
    module: &str,
    action: &str,
    arg_label: &str,
    expected_ty: &VarType,
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) {
    let Some(expr) = expect_module_expr_arg(arg, module, action, span, errors) else {
        return;
    };
    if let Some(ty) = infer_expr(
        expr,
        Some(expected_ty),
        symbols,
        let_targets,
        locals,
        fn_ctx,
        in_let,
        json_parse_types,
        errors,
    ) {
        if ty != *expected_ty {
            push_type_mismatch(
                errors,
                expr.span,
                format!(
                    "Tipo incompatível em {} de '{}:{}': esperado {:?}, recebido {:?}",
                    arg_label, module, action, expected_ty, ty
                ),
                expected_ty,
                &ty,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_extern_call(
    ext_mod: &ExternModuleInfo,
    module: &str,
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!(
                    "Função pura 'fn' não pode chamar função externa '{}:{}'",
                    module, action
                ),
            )
            .with_hint(
                "Chamadas 'extern' são consideradas impuras e não podem ser usadas em 'fn'; mova a chamada para um bloco.",
            ),
        );
        return None;
    }

    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!(
                    "Fórmula 'let' não pode chamar função externa '{}:{}'",
                    module, action
                ),
            )
            .with_hint(
                "Chamadas 'extern' são consideradas impuras e não podem ser usadas em fórmulas 'let'; atribua o resultado em um bloco usando 'attribute:'.",
            ),
        );
        return None;
    }

    let Some(fn_info) = ext_mod.functions.get(action) else {
        for arg in args {
            match arg {
                CallArg::Expr(e) => {
                    infer_expr(
                        e,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
                CallArg::Interpolated(parts) => {
                    for p in parts {
                        infer_expr(
                            p,
                            None,
                            symbols,
                            let_targets,
                            locals,
                            fn_ctx,
                            in_let,
                            json_parse_types,
                            errors,
                        );
                    }
                }
            }
        }
        errors.push(SemanticError::new(
            "E037",
            span,
            format!(
                "Função '{}' não declarada no módulo extern '{}'",
                action, module
            ),
        ));
        return None;
    };

    if expect_value && fn_info.return_type.is_none() {
        errors.push(
            SemanticError::new(
                "E031",
                span,
                format!(
                    "Ação extern '{}:{}' não retorna valor (void) e não pode ser usada em expressão",
                    module, action
                ),
            )
            .with_hint(format!(
                "Chame '{}:{}(...)' como uma instrução separada.",
                module, action
            )),
        );
    }

    if args.len() != fn_info.params.len() {
        errors.push(SemanticError::new(
            "E037",
            span,
            format!(
                "'{}:{}' espera {} argumento(s), mas recebeu {}",
                module,
                action,
                fn_info.params.len(),
                args.len()
            ),
        ));
    }

    for (i, arg) in args.iter().enumerate() {
        if let Some((param_name, expected_ty)) = fn_info.params.get(i) {
            let arg_label = format!("argumento '{}' ({})", param_name, i + 1);
            check_typed_arg(
                arg,
                module,
                action,
                &arg_label,
                expected_ty,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        } else if let Some(expr) = expect_module_expr_arg(arg, module, action, span, errors) {
            infer_expr(
                expr,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
        }
    }

    fn_info.return_type.clone()
}

#[allow(clippy::too_many_arguments)]
fn check_math_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    match action {
        "abs" | "floor" | "ceil" | "round" | "sqrt" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'math:{}' espera 1 argumento, mas recebeu {}",
                        action,
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "math",
                action,
                "argumento 1",
                &VarType::Num,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Num)
        }
        "min" | "max" | "pow" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'math:{}' espera 2 argumentos, mas recebeu {}",
                        action,
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "math",
                action,
                "argumento 1",
                &VarType::Num,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "math",
                action,
                "argumento 2",
                &VarType::Num,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Num)
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'math:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_text_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    match action {
        "len" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!("'text:len' espera 1 argumento, mas recebeu {}", args.len())));
                return None;
            }
            check_typed_arg(
                &args[0],
                "text",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Num)
        }
        "upper" | "lower" | "trim" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'text:{}' espera 1 argumento, mas recebeu {}",
                        action,
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "text",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        "contains" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'text:contains' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "text",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "text",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Bool)
        }
        "replace" => {
            if args.len() != 3 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'text:replace' espera 3 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            for (idx, label) in [
                (0usize, "argumento 1"),
                (1usize, "argumento 2"),
                (2usize, "argumento 3"),
            ] {
                check_typed_arg(
                    &args[idx],
                    "text",
                    action,
                    label,
                    &VarType::Text,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            }
            Some(VarType::Text)
        }
        "split" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'text:split' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "text",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "text",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::List(Box::new(VarType::Text)))
        }
        "join" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'text:join' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            let list_text_ty = VarType::List(Box::new(VarType::Text));
            check_typed_arg(
                &args[0],
                "text",
                action,
                "argumento 1",
                &list_text_ty,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "text",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'text:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_json_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    expected: Option<&VarType>,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    match action {
        "stringify" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'json:stringify' espera 1 argumento, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            if let Some(expr) = expect_module_expr_arg(&args[0], "json", action, span, errors) {
                if let Some(ty) = infer_expr(
                    expr,
                    None,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    validate_json_type(&ty, expr.span, &symbols.structs, &mut HashSet::new(), errors);
                }
            }
            Some(VarType::Text)
        }
        "parse" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'json:parse' espera 1 argumento, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "json",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            let Some(ty) = expected else {
                errors.push(
                    SemanticError::new(
                        "E038",
                        span,
                        "json:parse(...) requer tipo esperado no contexto",
                    )
                    .with_hint("Atribua json:parse(...) a uma variável tipada (ex.: 'attribute:cfg = json:parse(raw)') ou retorne-o de uma 'fn' tipada."),
                );
                return None;
            };
            validate_json_type(ty, span, &symbols.structs, &mut HashSet::new(), errors);
            json_parse_types.insert((span.start, span.end), ty.clone());
            Some(ty.clone())
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'json:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_convert_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    match action {
        "toText" | "toNum" | "toBool" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'convert:{}' espera 1 argumento, mas recebeu {}",
                        action,
                        args.len()
                    ),
                ));
                return None;
            }
            let Some(expr) = expect_module_expr_arg(&args[0], "convert", action, span, errors)
            else {
                return None;
            };
            if let Some(ty) = infer_expr(
                expr,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            ) {
                match action {
                    "toText" => {
                        if !matches!(
                            ty,
                            VarType::Num | VarType::Bool | VarType::Char | VarType::Text
                        ) {
                            errors.push(
                                SemanticError::new(
                                    "E031",
                                    expr.span,
                                    format!(
                                        "'convert:toText' aceita apenas Num, Bool, Char ou Text, recebido {:?}",
                                        ty
                                    ),
                                )
                                .with_hint(
                                    "Para serializar listas ou structs como texto, use json:stringify(valor).",
                                ),
                            );
                        }
                    }
                    "toNum" => {
                        if !matches!(ty, VarType::Text | VarType::Bool) {
                            let mut err = SemanticError::new(
                                "E031",
                                expr.span,
                                format!(
                                    "'convert:toNum' aceita apenas Text ou Bool, recebido {:?}",
                                    ty
                                ),
                            );
                            if ty == VarType::Char {
                                err = err.with_hint(
                                    "Converta 'char' para 'text' com convert:toText(valor) antes de chamar convert:toNum(...).",
                                );
                            }
                            errors.push(err);
                        }
                    }
                    "toBool" => {
                        if !matches!(ty, VarType::Num | VarType::Text) {
                            let mut err = SemanticError::new(
                                "E031",
                                expr.span,
                                format!(
                                    "'convert:toBool' aceita apenas Num ou Text, recebido {:?}",
                                    ty
                                ),
                            );
                            if ty == VarType::Char {
                                err = err.with_hint(
                                    "Converta 'char' para 'text' com convert:toText(valor) antes de chamar convert:toBool(...).",
                                );
                            }
                            errors.push(err);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            match action {
                "toText" => Some(VarType::Text),
                "toNum" => Some(VarType::Num),
                "toBool" => Some(VarType::Bool),
                _ => unreachable!(),
            }
        }
        _ => {
            errors.push(
                SemanticError::new(
                    "E037",
                    span,
                    format!("Ação desconhecida 'convert:{}'", action),
                )
                .with_hint("Ações disponíveis em 'convert:': toText, toNum, toBool."),
            );
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_file_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Função pura 'fn' não pode chamar 'file:{}'", action),
            )
            .with_hint("Operações 'file:' são assíncronas e impuras; execute-as dentro de um bloco."),
        );
        return None;
    }
    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Fórmula 'let' não pode chamar 'file:{}'", action),
            )
            .with_hint("Operações 'file:' são assíncronas e impuras; fórmulas 'let' devem ser puras."),
        );
        return None;
    }

    match action {
        "read" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!("'file:read' espera 1 argumento, mas recebeu {}", args.len())));
                return None;
            }
            check_typed_arg(
                &args[0],
                "file",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        "exists" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'file:exists' espera 1 argumento, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "file",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Bool)
        }
        "write" | "append" => {
            if expect_value {
                errors.push(SemanticError::new("E031", span, format!(
                        "Ação 'file:{}' não retorna valor e não pode ser usada em expressão",
                        action
                    )));
            }
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'file:{}' espera 2 argumentos, mas recebeu {}",
                        action,
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "file",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "file",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'file:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_time_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Função pura 'fn' não pode chamar 'time:{}'", action),
            )
            .with_hint("Operações 'time:' são impuras; execute-as dentro de um bloco."),
        );
        return None;
    }
    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Fórmula 'let' não pode chamar 'time:{}'", action),
            )
            .with_hint("Operações 'time:' são impuras; fórmulas 'let' devem ser puras e determinísticas."),
        );
        return None;
    }

    match action {
        "now" => {
            if !args.is_empty() {
                errors.push(SemanticError::new("E037", span, format!("'time:now' espera 0 argumentos, mas recebeu {}", args.len())));
                return None;
            }
            Some(VarType::Num)
        }
        "sleep" => {
            if expect_value {
                errors.push(SemanticError::new("E031", span, "Ação 'time:sleep' não retorna valor e não pode ser usada em expressão"
                        .to_string()));
            }
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!("'time:sleep' espera 1 argumento, mas recebeu {}", args.len())));
                return None;
            }
            check_typed_arg(
                &args[0],
                "time",
                action,
                "argumento 1",
                &VarType::Num,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'time:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_http_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Função pura 'fn' não pode chamar 'http:{}'", action),
            )
            .with_hint("Operações 'http:' são assíncronas e impuras; execute-as dentro de um bloco."),
        );
        return None;
    }
    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Fórmula 'let' não pode chamar 'http:{}'", action),
            )
            .with_hint("Operações 'http:' são assíncronas e impuras; fórmulas 'let' devem ser puras."),
        );
        return None;
    }

    match action {
        "get" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!("'http:get' espera 1 argumento, mas recebeu {}", args.len())));
                return None;
            }
            check_typed_arg(
                &args[0],
                "http",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        "post" | "postJson" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'http:{}' espera 2 argumentos, mas recebeu {}",
                        action,
                        args.len()
                    )));
                return None;
            }
            check_typed_arg(
                &args[0],
                "http",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "http",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'http:{}'", action)));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_dom_text_or_interp_arg(
    arg: &CallArg,
    action: &str,
    arg_label: &str,
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) {
    match arg {
        CallArg::Expr(_) => check_typed_arg(
            arg,
            "dom",
            action,
            arg_label,
            &VarType::Text,
            span,
            symbols,
            let_targets,
            locals,
            fn_ctx,
            in_let,
            json_parse_types,
            errors,
        ),
        CallArg::Interpolated(parts) => {
            for p in parts {
                infer_expr(
                    p,
                    None,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_dom_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    if fn_ctx.is_some() {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Função pura 'fn' não pode chamar 'dom:{}'", action),
            )
            .with_hint("O módulo 'dom:' é impuro e exclusivo de blocos no navegador/WebView."),
        );
        return None;
    }
    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!("Fórmula 'let' não pode chamar 'dom:{}'", action),
            )
            .with_hint("O módulo 'dom:' é impuro e exclusivo de blocos no navegador/WebView; fórmulas 'let' devem ser puras."),
        );
        return None;
    }

    match action {
        "setHtml" | "setText" | "appendHtml" | "setCss" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    format!(
                        "Ação 'dom:{}' não retorna valor e não pode ser usada em expressão",
                        action
                    ),
                ));
            }
            if args.len() != 2 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:{}' espera 2 argumentos, mas recebeu {}",
                        action,
                        args.len()
                    ),
                ));
                return None;
            }
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_dom_text_or_interp_arg(
                &args[1],
                action,
                "argumento 2",
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        "appendCss" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    "Ação 'dom:appendCss' não retorna valor e não pode ser usada em expressão",
                ));
            }
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:appendCss' espera 1 argumento, mas recebeu {}",
                        args.len()
                    ),
                ));
                return None;
            }
            check_dom_text_or_interp_arg(
                &args[0],
                action,
                "argumento 1",
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        "remove" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    "Ação 'dom:remove' não retorna valor e não pode ser usada em expressão",
                ));
            }
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:remove' espera 1 argumento, mas recebeu {}",
                        args.len()
                    ),
                ));
                return None;
            }
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        "setValue" | "addClass" | "removeClass" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    format!(
                        "Ação 'dom:{}' não retorna valor e não pode ser usada em expressão",
                        action
                    ),
                ));
            }
            if args.len() != 2 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:{}' espera 2 argumentos, mas recebeu {}",
                        action,
                        args.len()
                    ),
                ));
                return None;
            }
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "dom",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        "value" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:value' espera 1 argumento, mas recebeu {}",
                        args.len()
                    ),
                ));
                return None;
            }
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        "waitEvent" => {
            if args.len() != 2 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:waitEvent' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    ),
                ));
                return None;
            }
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "dom",
                action,
                "argumento 2",
                &VarType::Text,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        "waitClick" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!(
                        "'dom:waitClick' espera 1 argumento, mas recebeu {}",
                        args.len()
                    ),
                ));
                return None;
            }
            let expected_list = VarType::List(Box::new(VarType::Text));
            check_typed_arg(
                &args[0],
                "dom",
                action,
                "argumento 1",
                &expected_list,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            Some(VarType::Text)
        }
        _ => {
            errors.push(SemanticError::new(
                "E037",
                span,
                format!("Ação desconhecida 'dom:{}'", action),
            ));
            None
        }
    }
}

enum MutablePathStep<'a> {
    Field(&'a str, Span),
    Index(&'a Expr, Span),
}

fn extract_mutable_path(expr: &Expr) -> Option<(&str, Vec<MutablePathStep<'_>>)> {
    let mut steps = Vec::new();
    let mut current = expr;
    loop {
        match &current.kind {
            ExprKind::Ident(name) => {
                steps.reverse();
                return Some((name.as_str(), steps));
            }
            ExprKind::FieldAccess { target, field } => {
                steps.push(MutablePathStep::Field(field.as_str(), current.span));
                current = target;
            }
            ExprKind::Index { target, index } => {
                steps.push(MutablePathStep::Index(index, current.span));
                current = target;
            }
            _ => return None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_mutable_path_arg(
    arg: &CallArg,
    module: &str,
    action: &str,
    container_kind: &str,
    let_hint: &str,
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<(VarType, Span)> {
    if in_let {
        errors.push(
            SemanticError::new(
                "E034",
                span,
                format!(
                    "Fórmula 'let' não pode chamar operação mutadora '{}:{}'",
                    module, action
                ),
            )
            .with_hint(let_hint),
        );
        return None;
    }

    let expr = expect_module_expr_arg(arg, module, action, span, errors)?;
    let Some((root_name, steps)) = extract_mutable_path(expr) else {
        errors.push(SemanticError::new(
            "E032",
            expr.span,
            format!(
                "Ação '{}:{}' exige um caminho de {} mutável como primeiro argumento",
                module, action, container_kind
            ),
        ));
        return None;
    };
    let mut current_ty = check_mutable_target(
        root_name,
        expr.span,
        &format!("{}:{}", module, action),
        symbols,
        let_targets,
        locals,
        fn_ctx,
        errors,
    )?;

    for step in steps {
        match step {
            MutablePathStep::Field(field, step_span) => {
                let VarType::Struct(struct_name) = current_ty else {
                    errors.push(SemanticError::new(
                        "E031",
                        step_span,
                        format!(
                            "Acesso a campo '.{}' em '{}:{}' exige uma struct, recebido {:?}",
                            field, module, action, current_ty
                        ),
                    ));
                    return None;
                };
                let info = symbols.structs.get(&struct_name)?;
                let Some(field_ty) = info.field_map.get(field) else {
                    errors.push(SemanticError::new(
                        "E038",
                        step_span,
                        format!("Struct '{}' não possui o campo '{}'", struct_name, field),
                    ));
                    return None;
                };
                current_ty = field_ty.clone();
            }
            MutablePathStep::Index(idx_expr, step_span) => {
                let (expected_idx_ty, next_ty, container_label) = match current_ty {
                    VarType::List(inner) => (VarType::Num, *inner, "lista"),
                    VarType::Map(k, v) => (*k, *v, "mapa"),
                    other => {
                        errors.push(SemanticError::new(
                            "E031",
                            step_span,
                            format!(
                                "Indexação em '{}:{}' exige uma lista ou mapa, recebido {:?}",
                                module, action, other
                            ),
                        ));
                        return None;
                    }
                };
                if let Some(idx_ty) = infer_expr(
                    idx_expr,
                    Some(&expected_idx_ty),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    if idx_ty != expected_idx_ty {
                        push_type_mismatch(
                            errors,
                            idx_expr.span,
                            format!(
                                "Índice de {} em '{}:{}' deve ser {:?}, recebido {:?}",
                                container_label, module, action, expected_idx_ty, idx_ty
                            ),
                            &expected_idx_ty,
                            &idx_ty,
                        );
                    }
                }
                current_ty = next_ty;
            }
        }
    }

    Some((current_ty, expr.span))
}

#[allow(clippy::too_many_arguments)]
fn check_mutable_list_arg(
    arg: &CallArg,
    action: &str,
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<VarType> {
    let (current_ty, expr_span) = check_mutable_path_arg(
        arg,
        "list",
        action,
        "lista",
        "Use operações puras de 'list:' (list:len, list:slice, list:concat) dentro de 'let'.",
        span,
        symbols,
        let_targets,
        locals,
        fn_ctx,
        in_let,
        json_parse_types,
        errors,
    )?;

    match current_ty {
        VarType::List(inner) => Some(*inner),
        other => {
            errors.push(SemanticError::new(
                "E031",
                expr_span,
                format!(
                    "Ação 'list:{}' exige uma lista (list<T>), recebido {:?}",
                    action, other
                ),
            ));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_mutable_map_arg(
    arg: &CallArg,
    action: &str,
    span: Span,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
) -> Option<(VarType, VarType)> {
    let (current_ty, expr_span) = check_mutable_path_arg(
        arg,
        "map",
        action,
        "mapa",
        "Use operações puras de 'map:' (map:len, map:has, map:getOr, map:keys, map:values) dentro de 'let'.",
        span,
        symbols,
        let_targets,
        locals,
        fn_ctx,
        in_let,
        json_parse_types,
        errors,
    )?;

    match current_ty {
        VarType::Map(k, v) => Some((*k, *v)),
        other => {
            errors.push(SemanticError::new(
                "E031",
                expr_span,
                format!(
                    "Ação 'map:{}' exige um mapa (map<K, V>), recebido {:?}",
                    action, other
                ),
            ));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_map_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    expected: Option<&VarType>,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    let expect_map_arg = |arg: &CallArg,
                          errors: &mut Vec<SemanticError>,
                          json_parse_types: &mut HashMap<(usize, usize), VarType>|
     -> Option<(VarType, VarType)> {
        let expr = expect_module_expr_arg(arg, "map", action, span, errors)?;
        match infer_expr(
            expr,
            None,
            symbols,
            let_targets,
            locals,
            fn_ctx,
            in_let,
            json_parse_types,
            errors,
        ) {
            Some(VarType::Map(k, v)) => Some((*k, *v)),
            Some(other) => {
                errors.push(SemanticError::new(
                    "E031",
                    expr.span,
                    format!(
                        "'map:{}' exige um mapa (map<K, V>), recebido {:?}",
                        action, other
                    ),
                ));
                None
            }
            None => None,
        }
    };

    match action {
        "len" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:len' espera 1 argumento, mas recebeu {}", args.len()),
                ));
                return None;
            }
            expect_map_arg(&args[0], errors, json_parse_types)?;
            Some(VarType::Num)
        }
        "has" => {
            if args.len() != 2 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:has' espera 2 argumentos, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let kv = expect_map_arg(&args[0], errors, json_parse_types);
            if let Some((ref k_ty, _)) = kv {
                check_typed_arg(
                    &args[1],
                    "map",
                    action,
                    "chave",
                    k_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            } else if let Some(k_expr) = expect_module_expr_arg(&args[1], "map", action, span, errors) {
                infer_expr(
                    k_expr,
                    None,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            }
            Some(VarType::Bool)
        }
        "getOr" => {
            if args.len() != 3 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:getOr' espera 3 argumentos, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let kv = expect_map_arg(&args[0], errors, json_parse_types);
            if let Some((ref k_ty, ref v_ty)) = kv {
                check_typed_arg(
                    &args[1],
                    "map",
                    action,
                    "chave",
                    k_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                check_typed_arg(
                    &args[2],
                    "map",
                    action,
                    "valor padrão",
                    v_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                Some(v_ty.clone())
            } else {
                if let Some(k_expr) = expect_module_expr_arg(&args[1], "map", action, span, errors) {
                    infer_expr(
                        k_expr,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
                if let Some(f_expr) = expect_module_expr_arg(&args[2], "map", action, span, errors) {
                    infer_expr(
                        f_expr,
                        expected,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
                None
            }
        }
        "keys" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:keys' espera 1 argumento, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let (k_ty, _) = expect_map_arg(&args[0], errors, json_parse_types)?;
            Some(VarType::List(Box::new(k_ty)))
        }
        "values" => {
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:values' espera 1 argumento, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let (_, v_ty) = expect_map_arg(&args[0], errors, json_parse_types)?;
            Some(VarType::List(Box::new(v_ty)))
        }
        "set" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    "Ação 'map:set' não retorna valor e não pode ser usada em expressão",
                ));
            }
            if args.len() != 3 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:set' espera 3 argumentos, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let kv = check_mutable_map_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            if let Some((ref k_ty, ref v_ty)) = kv {
                check_typed_arg(
                    &args[1],
                    "map",
                    action,
                    "chave",
                    k_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
                check_typed_arg(
                    &args[2],
                    "map",
                    action,
                    "valor",
                    v_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            } else {
                if let Some(k_expr) = expect_module_expr_arg(&args[1], "map", action, span, errors) {
                    infer_expr(
                        k_expr,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
                if let Some(v_expr) = expect_module_expr_arg(&args[2], "map", action, span, errors) {
                    infer_expr(
                        v_expr,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    );
                }
            }
            None
        }
        "remove" => {
            if args.len() != 2 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:remove' espera 2 argumentos, mas recebeu {}", args.len()),
                ));
                return None;
            }
            let kv = check_mutable_map_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            if let Some((ref k_ty, _)) = kv {
                check_typed_arg(
                    &args[1],
                    "map",
                    action,
                    "chave",
                    k_ty,
                    span,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            } else if let Some(k_expr) = expect_module_expr_arg(&args[1], "map", action, span, errors) {
                infer_expr(
                    k_expr,
                    None,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                );
            }
            Some(VarType::Bool)
        }
        "clear" => {
            if expect_value {
                errors.push(SemanticError::new(
                    "E031",
                    span,
                    "Ação 'map:clear' não retorna valor e não pode ser usada em expressão",
                ));
            }
            if args.len() != 1 {
                errors.push(SemanticError::new(
                    "E037",
                    span,
                    format!("'map:clear' espera 1 argumento, mas recebeu {}", args.len()),
                ));
                return None;
            }
            check_mutable_map_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        _ => {
            errors.push(
                SemanticError::new(
                    "E037",
                    span,
                    format!("Ação desconhecida 'map:{}'", action),
                )
                .with_hint("Ações disponíveis em 'map:': len, has, getOr, keys, values, set, remove, clear."),
            );
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_list_call(
    action: &str,
    args: &[CallArg],
    span: Span,
    expected: Option<&VarType>,
    symbols: &SymbolTable,
    let_targets: &HashSet<String>,
    locals: &HashMap<String, LocalVarInfo>,
    fn_ctx: Option<&VarType>,
    in_let: bool,
    json_parse_types: &mut HashMap<(usize, usize), VarType>,
    errors: &mut Vec<SemanticError>,
    expect_value: bool,
) -> Option<VarType> {
    let expected_list = match expected {
        Some(VarType::List(_)) => expected,
        _ => None,
    };

    match action {
        "len" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!("'list:len' espera 1 argumento, mas recebeu {}", args.len())));
                return None;
            }
            let Some(expr) = expect_list_expr_arg(&args[0], action, span, errors) else {
                return None;
            };
            if let Some(ty) = infer_expr(
                expr,
                None,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            ) {
                if !matches!(ty, VarType::List(_)) {
                    errors.push(SemanticError::new("E031", expr.span, format!(
                            "'list:len' exige uma lista (list<T>), recebido {:?}",
                            ty
                        )));
                    return None;
                }
            } else {
                return None;
            }
            Some(VarType::Num)
        }
        "slice" => {
            if args.len() != 3 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:slice' espera 3 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            let mut elem_ty = None;
            if let Some(xs_expr) = expect_list_expr_arg(&args[0], action, span, errors) {
                if let Some(ty) = infer_expr(
                    xs_expr,
                    expected_list,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    match ty {
                        VarType::List(inner) => elem_ty = Some(*inner),
                        other => {
                            errors.push(SemanticError::new("E031", xs_expr.span, format!(
                                    "'list:slice' exige uma lista (list<T>) como primeiro argumento, recebido {:?}",
                                    other
                                )));
                        }
                    }
                }
            }
            for (idx, label) in [(1usize, "início"), (2usize, "fim")] {
                if let Some(bound_expr) = expect_list_expr_arg(&args[idx], action, span, errors) {
                    if let Some(ty) = infer_expr(
                        bound_expr,
                        None,
                        symbols,
                        let_targets,
                        locals,
                        fn_ctx,
                        in_let,
                        json_parse_types,
                        errors,
                    ) {
                        if ty != VarType::Num {
                            push_type_mismatch(
                                errors,
                                bound_expr.span,
                                format!(
                                    "Índice de {} em 'list:slice' deve ser Num, recebido {:?}",
                                    label, ty
                                ),
                                &VarType::Num,
                                &ty,
                            );
                        }
                    }
                }
            }
            elem_ty.map(|t| VarType::List(Box::new(t)))
        }
        "concat" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:concat' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            let a_ty = if let Some(a_expr) = expect_list_expr_arg(&args[0], action, span, errors) {
                match infer_expr(
                    a_expr,
                    expected_list,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    Some(VarType::List(inner)) => Some((VarType::List(inner), a_expr.span)),
                    Some(other) => {
                        errors.push(SemanticError::new("E031", a_expr.span, format!(
                                "'list:concat' exige listas (list<T>), recebido {:?} no primeiro argumento",
                                other
                            )));
                        None
                    }
                    None => None,
                }
            } else {
                None
            };

            let b_expected = a_ty.as_ref().map(|(t, _)| t).or(expected_list);
            let b_ty = if let Some(b_expr) = expect_list_expr_arg(&args[1], action, span, errors) {
                match infer_expr(
                    b_expr,
                    b_expected,
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    Some(VarType::List(inner)) => Some((VarType::List(inner), b_expr.span)),
                    Some(other) => {
                        errors.push(SemanticError::new("E031", b_expr.span, format!(
                                "'list:concat' exige listas (list<T>), recebido {:?} no segundo argumento",
                                other
                            )));
                        None
                    }
                    None => None,
                }
            } else {
                None
            };

            match (a_ty, b_ty) {
                (Some((ta, _)), Some((tb, b_span))) => {
                    if ta != tb {
                        errors.push(SemanticError::new("E031", b_span, format!(
                                "'list:concat' exige listas do mesmo tipo: {:?} e {:?}",
                                ta, tb
                            )));
                        None
                    } else {
                        Some(ta)
                    }
                }
                _ => None,
            }
        }
        "push" => {
            if expect_value {
                errors.push(SemanticError::new("E031", span, "Ação 'list:push' não retorna valor e não pode ser usada em expressão"
                        .to_string()));
            }
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:push' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            let elem_ty = check_mutable_list_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            if let Some(val_expr) = expect_list_expr_arg(&args[1], action, span, errors) {
                if let Some(val_ty) = infer_expr(
                    val_expr,
                    elem_ty.as_ref(),
                    symbols,
                    let_targets,
                    locals,
                    fn_ctx,
                    in_let,
                    json_parse_types,
                    errors,
                ) {
                    if let Some(expected_elem) = &elem_ty {
                        if val_ty != *expected_elem {
                            push_type_mismatch(
                                errors,
                                val_expr.span,
                                format!(
                                    "Tipo incompatível em 'list:push': esperado {:?}, recebido {:?}",
                                    expected_elem, val_ty
                                ),
                                expected_elem,
                                &val_ty,
                            );
                        }
                    }
                }
            }
            None
        }
        "clear" => {
            if expect_value {
                errors.push(SemanticError::new("E031", span, "Ação 'list:clear' não retorna valor e não pode ser usada em expressão"
                        .to_string()));
            }
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:clear' espera 1 argumento, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_mutable_list_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            None
        }
        "pop" => {
            if args.len() != 1 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:pop' espera 1 argumento, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            check_mutable_list_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            )
        }
        "removeAt" => {
            if args.len() != 2 {
                errors.push(SemanticError::new("E037", span, format!(
                        "'list:removeAt' espera 2 argumentos, mas recebeu {}",
                        args.len()
                    )));
                return None;
            }
            let elem_ty = check_mutable_list_arg(
                &args[0],
                action,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            check_typed_arg(
                &args[1],
                "list",
                action,
                "índice",
                &VarType::Num,
                span,
                symbols,
                let_targets,
                locals,
                fn_ctx,
                in_let,
                json_parse_types,
                errors,
            );
            elem_ty
        }
        _ => {
            errors.push(SemanticError::new("E037", span, format!("Ação desconhecida 'list:{}'", action)));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lexer::Lexer;
    use crate::parser::parser::Parser;
    use crate::semantic::{analyze_for_target, symbols::SemanticError};
    use crate::Target;

    fn check(src: &str, target: Target) -> Result<(), Vec<SemanticError>> {
        let tokens = Lexer::new(src).tokenize().expect("lexer ok");
        let program = Parser::new(tokens).parse_program().expect("parser ok");
        analyze_for_target(&program, target).map(|_| ())
    }

    #[test]
    fn extern_valid_in_node_and_web_targets() {
        let src = "\
struct Item(
  text: id
  num: qty
)

extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
  fn logTag(text: tag)
  fn summarize(Item: item) -> map<text, num>
)

vars(
  num: n
  text: label
  map<text, num>: summary
)

main(
  attribute:n = helper:clamp(150, 0, 100)
  attribute:label = helper:fetchLabel('abc')
  helper:logTag('ok')
  attribute:summary = helper:summarize(Item(id = 'a', qty = 2))
)
";
        assert!(check(src, Target::Node).is_ok());
        assert!(check(src, Target::Web).is_ok());
    }

    #[test]
    fn extern_symbol_collisions_and_type_validation() {
        for stdlib in [
            "console", "list", "map", "math", "text", "json", "convert", "file", "time", "http",
            "dom",
        ] {
            let src = format!("extern './x.mjs' as {stdlib} ( fn f() -> num )");
            let errs = check(&src, Target::Node).unwrap_err();
            assert!(errs.iter().any(|e| e.code == "E030"), "stdlib={stdlib}: {errs:?}");
        }

        let dup_alias = "\
extern './a.mjs' as h ( fn a() -> num )
extern './b.mjs' as h ( fn b() -> num )
";
        assert!(check(dup_alias, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E030"));

        let dup_fn = "extern './a.mjs' as h ( fn a() -> num\n fn a() -> text )";
        assert!(check(dup_fn, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E030"));

        let bad_struct = "extern './a.mjs' as h ( fn a(Ghost: g) -> num )";
        assert!(check(bad_struct, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E030"));

        let bad_ret_struct = "extern './a.mjs' as h ( fn a() -> Ghost )";
        assert!(check(bad_ret_struct, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E030"));

        let bad_map_key = "extern './a.mjs' as h ( fn a(map<list<num>, text>: m) -> num )";
        assert!(check(bad_map_key, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E031"));
    }

    #[test]
    fn extern_call_purity_arity_types_void_and_interpolation() {
        let in_fn = "\
extern './a.mjs' as h ( fn add(num: a, num: b) -> num )
fn f() -> num (
  return h:add(1, 2)
)
";
        let errs = check(in_fn, Target::Node).unwrap_err();
        assert!(errs.iter().any(|e| e.code == "E034" && e.hint.is_some()));

        let in_let = "\
extern './a.mjs' as h ( fn add(num: a, num: b) -> num )
vars( num: x, y )
main(
  let (h:add(x, 1) = y)
)
";
        let errs = check(in_let, Target::Node).unwrap_err();
        assert!(errs.iter().any(|e| e.code == "E034" && e.hint.is_some()));

        let unknown_fn = "\
extern './a.mjs' as h ( fn ok() -> num )
main( h:missing() )
";
        assert!(check(unknown_fn, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E037"));

        let bad_arity = "\
extern './a.mjs' as h ( fn add(num: a, num: b) -> num )
vars( num: x )
main( attribute:x = h:add(1) )
";
        assert!(check(bad_arity, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E037"));

        let bad_type = "\
extern './a.mjs' as h ( fn add(num: a, num: b) -> num )
vars( num: x )
main( attribute:x = h:add(1, 'dois') )
";
        assert!(check(bad_type, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E031"));

        let interp = "\
extern './a.mjs' as h ( fn log(text: s) )
vars( text: who )
main( h:log('hi ' who) )
";
        assert!(check(interp, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E031"));

        let void_expr = "\
extern './a.mjs' as h ( fn log(text: s) )
vars( text: x )
main( attribute:x = h:log('hi') )
";
        assert!(check(void_expr, Target::Node)
            .unwrap_err()
            .iter()
            .any(|e| e.code == "E031"));
    }
}
