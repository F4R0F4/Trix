use std::collections::{HashMap, HashSet};
use crate::lexer::Span;
use crate::parser::ast::*;
use crate::semantic::symbols::SemanticError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Unvisited,
    Visiting,
    Visited,
}

/// Constrói o grafo de dependências de todas as fórmulas `let`, valida regras de
/// declaração e detecta ciclos.
pub fn check_let_cycles(
    program: &Program,
) -> (HashMap<String, HashSet<String>>, Vec<SemanticError>) {
    let mut deps: HashMap<String, HashSet<String>> = HashMap::new();
    let mut target_spans: HashMap<String, Span> = HashMap::new();
    let mut errors = Vec::new();

    for item in &program.items {
        match item {
            TopLevelItem::VarsBlock(_)
            | TopLevelItem::FnDef(_)
            | TopLevelItem::StructDef(_)
            | TopLevelItem::ExternBlock(_)
            | TopLevelItem::Import { .. } => {}
            TopLevelItem::Block(block) => {
                collect_stmts(&block.body, false, &mut deps, &mut target_spans, &mut errors)
            }
            TopLevelItem::Stmt(stmt) => {
                collect_stmt(stmt, false, &mut deps, &mut target_spans, &mut errors)
            }
        }
    }

    let mut state: HashMap<String, VisitState> = deps
        .keys()
        .map(|k| (k.clone(), VisitState::Unvisited))
        .collect();

    let nodes: Vec<String> = deps.keys().cloned().collect();
    for node in nodes {
        if state.get(&node).copied() == Some(VisitState::Unvisited) {
            dfs(
                &node,
                &deps,
                &target_spans,
                &mut state,
                &mut Vec::new(),
                &mut errors,
            );
        }
    }

    (deps, errors)
}

fn collect_stmts(
    stmts: &[Stmt],
    in_restricted_scope: bool,
    deps: &mut HashMap<String, HashSet<String>>,
    spans: &mut HashMap<String, Span>,
    errors: &mut Vec<SemanticError>,
) {
    for stmt in stmts {
        collect_stmt(stmt, in_restricted_scope, deps, spans, errors);
    }
}

fn collect_stmt(
    stmt: &Stmt,
    in_restricted_scope: bool,
    deps: &mut HashMap<String, HashSet<String>>,
    spans: &mut HashMap<String, Span>,
    errors: &mut Vec<SemanticError>,
) {
    match stmt {
        Stmt::LetFormula { expr, target, span } => {
            if in_restricted_scope {
                errors.push(
                    SemanticError::new(
                        "E033",
                        *span,
                        format!(
                            "Fórmula 'let (... = {})' não pode ser declarada dentro de 'if'/'else', loops ('while'/'for') ou 'try'/'catch'",
                            target
                        ),
                    )
                    .with_hint(
                        "Declare fórmulas 'let (... = destino)' no nível superior ou diretamente no corpo de um bloco.",
                    ),
                );
                return;
            }
            if deps.contains_key(target) {
                errors.push(
                    SemanticError::new(
                        "E032",
                        *span,
                        format!(
                            "Variável '{}' já possui uma fórmula 'let' declarada anteriormente",
                            target
                        ),
                    )
                    .with_hint(
                        "Cada variável pode ser destino de no máximo uma fórmula 'let'; use outro nome ou remova a declaração duplicada.",
                    ),
                );
                return;
            }
            let mut idents = HashSet::new();
            collect_expr_idents(expr, &mut idents);
            deps.insert(target.clone(), idents);
            spans.insert(target.clone(), *span);
        }
        Stmt::Pipe { steps, .. } => {
            collect_stmts(steps, in_restricted_scope, deps, spans, errors)
        }
        Stmt::If {
            then_body,
            else_body,
            ..
        } => {
            collect_stmts(then_body, true, deps, spans, errors);
            if let Some(else_stmts) = else_body {
                collect_stmts(else_stmts, true, deps, spans, errors);
            }
        }
        Stmt::While { body, .. } | Stmt::For { body, .. } => {
            collect_stmts(body, true, deps, spans, errors);
        }
        Stmt::TryCatch {
            try_body,
            catch_body,
            ..
        } => {
            collect_stmts(try_body, true, deps, spans, errors);
            collect_stmts(catch_body, true, deps, spans, errors);
        }
        _ => {}
    }
}

fn collect_expr_idents(expr: &Expr, out: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::Ident(name) => {
            out.insert(name.clone());
        }
        ExprKind::Unary { expr: inner, .. } => collect_expr_idents(inner, out),
        ExprKind::Binary { left, right, .. } => {
            collect_expr_idents(left, out);
            collect_expr_idents(right, out);
        }
        ExprKind::Call { args, .. } => {
            for arg in args {
                match arg {
                    CallArg::Expr(e) => collect_expr_idents(e, out),
                    CallArg::Interpolated(parts) => {
                        for p in parts {
                            collect_expr_idents(p, out);
                        }
                    }
                }
            }
        }
        ExprKind::FnCall { args, .. } => {
            for arg in args {
                collect_expr_idents(arg, out);
            }
        }
        ExprKind::ListLit(elems) => {
            for elem in elems {
                collect_expr_idents(elem, out);
            }
        }
        ExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_expr_idents(k, out);
                collect_expr_idents(v, out);
            }
        }
        ExprKind::Index { target, index } => {
            collect_expr_idents(target, out);
            collect_expr_idents(index, out);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, val) in fields {
                collect_expr_idents(val, out);
            }
        }
        ExprKind::FieldAccess { target, .. } => {
            collect_expr_idents(target, out);
        }
        ExprKind::Number(_) | ExprKind::StringLit(_) | ExprKind::Bool(_) => {}
    }
}

fn dfs(
    node: &str,
    deps: &HashMap<String, HashSet<String>>,
    spans: &HashMap<String, Span>,
    state: &mut HashMap<String, VisitState>,
    stack: &mut Vec<String>,
    errors: &mut Vec<SemanticError>,
) {
    state.insert(node.to_string(), VisitState::Visiting);
    stack.push(node.to_string());

    if let Some(neighbors) = deps.get(node) {
        for next in neighbors {
            if !deps.contains_key(next) {
                continue; // variável comum (não é destino de `let`)
            }
            match state.get(next).copied().unwrap_or(VisitState::Unvisited) {
                VisitState::Unvisited => dfs(next, deps, spans, state, stack, errors),
                VisitState::Visiting => {
                    let cycle_start = stack.iter().position(|s| s == next).unwrap_or(0);
                    let mut cycle = stack[cycle_start..].to_vec();
                    cycle.push(next.clone());
                    let span = spans
                        .get(node)
                        .copied()
                        .unwrap_or(Span { start: 0, end: 0 });
                    errors.push(
                        SemanticError::new(
                            "E035",
                            span,
                            format!(
                                "Ciclo detectado em fórmulas 'let': {}",
                                cycle.join(" -> ")
                            ),
                        )
                        .with_hint(
                            "Quebre a dependência circular fazendo uma das fórmulas depender de uma variável comum em vez de outro alvo 'let'.",
                        ),
                    );
                }
                VisitState::Visited => {}
            }
        }
    }

    stack.pop();
    state.insert(node.to_string(), VisitState::Visited);
}
