use std::collections::HashSet;
use crate::parser::ast::*;
use crate::semantic::SemanticContext;

pub fn generate(program: &Program, ctx: &SemanticContext) -> String {
    let mut out = String::new();

    // Runtime padrão embutido (_console + controle de ciclo de vida)
    out.push_str(RUNTIME_JS);
    out.push('\n');

    // Funções fábrica para valores padrão de structs
    let struct_names: HashSet<String> = ctx.symbols.structs.keys().cloned().collect();
    let mut structs: Vec<(&String, &crate::semantic::symbols::StructInfo)> =
        ctx.symbols.structs.iter().collect();
    structs.sort_by_key(|(name, _)| *name);
    for (name, info) in structs {
        let fields_js = info
            .fields
            .iter()
            .map(|(fname, fty)| format!("{fname}: {}", default_value_js(fty)))
            .collect::<Vec<_>>()
            .join(", ");
        if fields_js.is_empty() {
            out.push_str(&format!(
                "function _default_{name}() {{\n  return {{}};\n}}\n\n"
            ));
        } else {
            out.push_str(&format!(
                "function _default_{name}() {{\n  return {{ {fields_js} }};\n}}\n\n"
            ));
        }
    }

    // Estado global reativo (vars) + getters lazy (let)
    let let_targets: HashSet<String> = ctx.let_deps.keys().cloned().collect();
    out.push_str("const state = {\n");
    let mut vars: Vec<(&String, &crate::semantic::symbols::VarInfo)> =
        ctx.symbols.vars.iter().collect();
    vars.sort_by_key(|(name, _)| *name);
    for (name, info) in vars {
        if let_targets.contains(name) {
            continue; // será emitido como getter se houver fórmula let
        }
        let default_val = default_value_js(&info.var_type);
        out.push_str(&format!("  {name}: {default_val},\n"));
    }

    // Coleta fórmulas `let` para emitir como getters reativos
    let mut formulas = Vec::new();
    for item in &program.items {
        match item {
            TopLevelItem::Block(b) => collect_formulas(&b.body, &mut formulas),
            TopLevelItem::Stmt(s) => collect_formula_stmt(s, &mut formulas),
            TopLevelItem::VarsBlock(_) | TopLevelItem::FnDef(_) | TopLevelItem::StructDef(_) => {}
        }
    }
    let empty_locals = HashSet::new();
    for (target, expr) in formulas {
        out.push_str(&format!(
            "  get {target}() {{ return {}; }},\n",
            emit_expr(expr, &empty_locals, &struct_names, false)
        ));
    }
    out.push_str("};\n\n");

    // Mapa de blocos ativos (nome -> AbortController) para load idempotente e kill com cancelamento real
    out.push_str("const _active = new Map();\n\n");

    let mut loop_counter = 0usize;

    // Declaração das funções puras síncronas (`fn`)
    for item in &program.items {
        if let TopLevelItem::FnDef(f) = item {
            let mut locals = HashSet::new();
            let params_js = f
                .params
                .iter()
                .map(|p| {
                    locals.insert(p.name.clone());
                    format!("_local_{}", p.name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("function _fn_{}({params_js}) {{\n", f.name));
            for stmt in &f.body {
                out.push_str(&emit_stmt(
                    stmt,
                    "",
                    false,
                    1,
                    &mut loop_counter,
                    &mut locals,
                    &struct_names,
                ));
            }
            out.push_str("}\n\n");
        }
    }

    // Declaração dos blocos
    for item in &program.items {
        if let TopLevelItem::Block(block) = item {
            let mut locals = HashSet::new();
            let params_js = block
                .params
                .iter()
                .map(|p| {
                    locals.insert(p.name.clone());
                    format!("_local_{}", p.name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "async function _block_{}({params_js}) {{\n",
                block.name
            ));
            out.push_str(&format!("  if (_active.has(\"{}\")) return;\n", block.name));
            out.push_str("  const _ctrl = new AbortController();\n");
            out.push_str(&format!("  _active.set(\"{}\", _ctrl);\n", block.name));
            out.push_str("  try {\n");
            for stmt in &block.body {
                out.push_str(&emit_stmt(
                    stmt,
                    &block.name,
                    true,
                    2,
                    &mut loop_counter,
                    &mut locals,
                    &struct_names,
                ));
            }
            out.push_str("  } finally {\n");
            out.push_str(&format!(
                "    if (_active.get(\"{}\") === _ctrl) _active.delete(\"{}\");\n",
                block.name, block.name
            ));
            out.push_str("  }\n");
            out.push_str("}\n\n");
        }
    }

    // Execução de instruções de topo (ex.: load:main())
    out.push_str("async function _entry() {\n");
    let mut entry_locals = HashSet::new();
    for item in &program.items {
        if let TopLevelItem::Stmt(stmt) = item {
            out.push_str(&emit_stmt(
                stmt,
                "",
                false,
                1,
                &mut loop_counter,
                &mut entry_locals,
                &struct_names,
            ));
        }
    }
    out.push_str("  _console.close();\n");
    out.push_str("}\n\n");
    out.push_str("await _entry();\n");

    out
}

fn collect_formulas<'a>(stmts: &'a [Stmt], out: &mut Vec<(&'a str, &'a Expr)>) {
    for stmt in stmts {
        collect_formula_stmt(stmt, out);
    }
}

fn collect_formula_stmt<'a>(stmt: &'a Stmt, out: &mut Vec<(&'a str, &'a Expr)>) {
    match stmt {
        Stmt::LetFormula { expr, target, .. } => out.push((target.as_str(), expr)),
        Stmt::Pipe { steps, .. } => collect_formulas(steps, out),
        Stmt::If {
            then_body,
            else_body,
            ..
        } => {
            collect_formulas(then_body, out);
            if let Some(e) = else_body {
                collect_formulas(e, out);
            }
        }
        _ => {}
    }
}

fn default_value_js(var_type: &VarType) -> String {
    match var_type {
        VarType::Num => "0".to_string(),
        VarType::Text | VarType::Char => "\"\"".to_string(),
        VarType::Bool => "false".to_string(),
        VarType::List(_) => "[]".to_string(),
        VarType::Struct(name) => format!("_default_{name}()"),
    }
}

fn var_ref(name: &str, locals: &HashSet<String>) -> String {
    if locals.contains(name) {
        format!("_local_{name}")
    } else {
        format!("state.{name}")
    }
}

fn is_abortable_console_read(module: &str, action: &str) -> bool {
    module == "console"
        && matches!(
            action,
            "read" | "readNum" | "readChar" | "readBool" | "readKey"
        )
}

fn condition_contains_call(cond: &Condition) -> bool {
    match cond {
        Condition::Expr(e) => expr_contains_call(e),
        Condition::Distributed { value, .. } => expr_contains_call(value),
    }
}

fn expr_contains_call(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { module, args, .. } => {
            if module == "list" {
                args.iter().any(|arg| match arg {
                    CallArg::Expr(e) => expr_contains_call(e),
                    CallArg::Interpolated(parts) => parts.iter().any(expr_contains_call),
                })
            } else {
                true
            }
        }
        ExprKind::Unary { expr: inner, .. } => expr_contains_call(inner),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_call(left) || expr_contains_call(right)
        }
        ExprKind::FnCall { args, .. } => args.iter().any(expr_contains_call),
        ExprKind::ListLit(elems) => elems.iter().any(expr_contains_call),
        ExprKind::Index { target, index } => {
            expr_contains_call(target) || expr_contains_call(index)
        }
        ExprKind::StructLit { fields, .. } => fields.iter().any(|(_, e)| expr_contains_call(e)),
        ExprKind::FieldAccess { target, .. } => expr_contains_call(target),
        ExprKind::Number(_) | ExprKind::StringLit(_) | ExprKind::Bool(_) | ExprKind::Ident(_) => {
            false
        }
    }
}

fn emit_call_expr(
    module: &str,
    action: &str,
    args: &[CallArg],
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    in_block: bool,
) -> String {
    let mut emitted = args
        .iter()
        .map(|a| emit_call_arg(a, locals, struct_names, in_block))
        .collect::<Vec<_>>();
    if in_block && is_abortable_console_read(module, action) {
        if emitted.is_empty() {
            emitted.push("\"\"".to_string());
        }
        emitted.push("_ctrl.signal".to_string());
    }
    let joined = emitted.join(", ");
    format!("_{module}.{action}({joined})")
}

fn emit_stmt(
    stmt: &Stmt,
    current_block: &str,
    in_block: bool,
    indent: usize,
    loop_counter: &mut usize,
    locals: &mut HashSet<String>,
    struct_names: &HashSet<String>,
) -> String {
    let pad = "  ".repeat(indent);
    match stmt {
        Stmt::LocalVars { decls, .. } => {
            let mut out = String::new();
            for decl in decls {
                let default_val = default_value_js(&decl.var_type);
                for name in &decl.names {
                    locals.insert(name.clone());
                    out.push_str(&format!("{pad}let _local_{name} = {default_val};\n"));
                }
            }
            out
        }
        Stmt::Attribute { target, value, .. } => {
            let target_ref = var_ref(target, locals);
            let mut out = format!(
                "{pad}{target_ref} = {};\n",
                emit_expr(value, locals, struct_names, in_block)
            );
            if in_block && expr_contains_call(value) {
                out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out
        }
        Stmt::AttributeIndex {
            target,
            index,
            value,
            ..
        } => {
            let target_ref = var_ref(target, locals);
            let idx_js = emit_expr(index, locals, struct_names, in_block);
            let val_js = emit_expr(value, locals, struct_names, in_block);
            let mut out = format!("{pad}_list.set({target_ref}, {idx_js}, {val_js});\n");
            if in_block && (expr_contains_call(index) || expr_contains_call(value)) {
                out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out
        }
        Stmt::AttributePath {
            target,
            steps,
            value,
            ..
        } => {
            let Some((last, prefix)) = steps.split_last() else {
                return String::new();
            };
            let mut base = var_ref(target, locals);
            let mut has_async = expr_contains_call(value);
            for step in prefix {
                match step {
                    AccessStep::Field(f) => {
                        base = format!("{base}.{f}");
                    }
                    AccessStep::Index(idx) => {
                        if expr_contains_call(idx) {
                            has_async = true;
                        }
                        let idx_js = emit_expr(idx, locals, struct_names, in_block);
                        base = format!("_list.get({base}, {idx_js})");
                    }
                }
            }
            let val_js = emit_expr(value, locals, struct_names, in_block);
            let mut out = match last {
                AccessStep::Field(f) => format!("{pad}{base}.{f} = {val_js};\n"),
                AccessStep::Index(idx) => {
                    if expr_contains_call(idx) {
                        has_async = true;
                    }
                    let idx_js = emit_expr(idx, locals, struct_names, in_block);
                    format!("{pad}_list.set({base}, {idx_js}, {val_js});\n")
                }
            };
            if in_block && has_async {
                out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out
        }
        Stmt::LetFormula { .. } => {
            // Já emitido como getter reativo em `state`
            String::new()
        }
        Stmt::Load { target, args, .. } => {
            let emitted_args = args
                .iter()
                .map(|a| emit_expr(a, locals, struct_names, in_block))
                .collect::<Vec<_>>()
                .join(", ");
            let mut out = format!("{pad}await _block_{target}({emitted_args});\n");
            if in_block {
                out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out
        }
        Stmt::Kill { target, .. } => {
            if in_block && target == current_block {
                format!(
                    "{pad}_active.get(\"{target}\")?.abort(); _active.delete(\"{target}\"); return;\n"
                )
            } else {
                format!("{pad}_active.get(\"{target}\")?.abort(); _active.delete(\"{target}\");\n")
            }
        }
        Stmt::Call {
            module,
            action,
            args,
            ..
        } => {
            let call_js = emit_call_expr(module, action, args, locals, struct_names, in_block);
            if module == "list" {
                let mut out = format!("{pad}{call_js};\n");
                let has_async_arg = args.iter().any(|arg| match arg {
                    CallArg::Expr(e) => expr_contains_call(e),
                    CallArg::Interpolated(parts) => parts.iter().any(expr_contains_call),
                });
                if in_block && has_async_arg {
                    out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
                }
                out
            } else {
                let mut out = format!("{pad}await {call_js};\n");
                if in_block {
                    out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
                }
                out
            }
        }
        Stmt::Pipe { steps, .. } => {
            let mut out = String::new();
            for step in steps {
                out.push_str(&emit_stmt(
                    step,
                    current_block,
                    in_block,
                    indent,
                    loop_counter,
                    locals,
                    struct_names,
                ));
            }
            out
        }
        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            let cond_js = emit_condition(condition, locals, struct_names, in_block);
            let mut out = if in_block && condition_contains_call(condition) {
                let id = *loop_counter;
                *loop_counter += 1;
                format!(
                    "{pad}const _cond_{id} = {cond_js};\n{pad}if (_ctrl.signal.aborted) return;\n{pad}if (_cond_{id}) {{\n"
                )
            } else {
                format!("{pad}if ({cond_js}) {{\n")
            };
            for s in then_body {
                out.push_str(&emit_stmt(
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                ));
            }
            if let Some(else_stmts) = else_body {
                out.push_str(&format!("{pad}}} else {{\n"));
                for s in else_stmts {
                    out.push_str(&emit_stmt(
                        s,
                        current_block,
                        in_block,
                        indent + 1,
                        loop_counter,
                        locals,
                        struct_names,
                    ));
                }
            }
            out.push_str(&format!("{pad}}}\n"));
            out
        }
        Stmt::While {
            condition, body, ..
        } => {
            let mut out = format!(
                "{pad}while ({}) {{\n",
                emit_condition(condition, locals, struct_names, in_block)
            );
            if in_block {
                let inner_pad = "  ".repeat(indent + 1);
                out.push_str(&format!("{inner_pad}if (_ctrl.signal.aborted) return;\n"));
            }
            for s in body {
                out.push_str(&emit_stmt(
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                ));
            }
            out.push_str(&format!("{pad}}}\n"));
            out
        }
        Stmt::For {
            var,
            source,
            body,
            ..
        } => match source {
            ForSource::Range { start, end } => {
                let start_js = emit_expr(start, locals, struct_names, in_block);
                let end_js = emit_expr(end, locals, struct_names, in_block);
                let id = *loop_counter;
                *loop_counter += 1;
                let inner_pad = "  ".repeat(indent + 1);
                let body_pad = "  ".repeat(indent + 2);
                let mut out = format!("{pad}{{\n");
                out.push_str(&format!("{inner_pad}const _end_{id} = {end_js};\n"));
                out.push_str(&format!(
                    "{inner_pad}for (let _local_{var} = {start_js}; _local_{var} < _end_{id}; _local_{var}++) {{\n"
                ));
                if in_block {
                    out.push_str(&format!("{body_pad}if (_ctrl.signal.aborted) return;\n"));
                }
                let inserted = locals.insert(var.clone());
                for s in body {
                    out.push_str(&emit_stmt(
                        s,
                        current_block,
                        in_block,
                        indent + 2,
                        loop_counter,
                        locals,
                        struct_names,
                    ));
                }
                if inserted {
                    locals.remove(var);
                }
                out.push_str(&format!("{inner_pad}}}\n"));
                out.push_str(&format!("{pad}}}\n"));
                out
            }
            ForSource::Iterable(expr) => {
                let expr_js = emit_expr(expr, locals, struct_names, in_block);
                let body_pad = "  ".repeat(indent + 1);
                let mut out = format!("{pad}for (const _local_{var} of {expr_js}) {{\n");
                if in_block {
                    out.push_str(&format!("{body_pad}if (_ctrl.signal.aborted) return;\n"));
                }
                let inserted = locals.insert(var.clone());
                for s in body {
                    out.push_str(&emit_stmt(
                        s,
                        current_block,
                        in_block,
                        indent + 1,
                        loop_counter,
                        locals,
                        struct_names,
                    ));
                }
                if inserted {
                    locals.remove(var);
                }
                out.push_str(&format!("{pad}}}\n"));
                out
            }
        },
        Stmt::Break { .. } => format!("{pad}break;\n"),
        Stmt::Continue { .. } => format!("{pad}continue;\n"),
        Stmt::Return { value, .. } => {
            format!(
                "{pad}return {};\n",
                emit_expr(value, locals, struct_names, in_block)
            )
        }
    }
}

fn emit_condition(
    cond: &Condition,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    in_block: bool,
) -> String {
    match cond {
        Condition::Expr(e) => emit_expr(e, locals, struct_names, in_block),
        Condition::Distributed {
            left,
            logic,
            right,
            op,
            value,
            ..
        } => {
            let logic_js = match logic {
                LogicOp::Or => "||",
                LogicOp::And => "&&",
            };
            let op_js = match op {
                CompareOp::EqEq => "===",
                CompareOp::NotEq => "!==",
                CompareOp::Lt => "<",
                CompareOp::LtEq => "<=",
                CompareOp::Gt => ">",
                CompareOp::GtEq => ">=",
            };
            let left_ref = var_ref(left, locals);
            let right_ref = var_ref(right, locals);
            let val_js = emit_expr(value, locals, struct_names, in_block);
            format!("({left_ref} {op_js} {val_js}) {logic_js} ({right_ref} {op_js} {val_js})")
        }
    }
}

fn emit_call_arg(
    arg: &CallArg,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    in_block: bool,
) -> String {
    match arg {
        CallArg::Expr(e) => emit_expr(e, locals, struct_names, in_block),
        CallArg::Interpolated(parts) => {
            let mut tpl = String::from("`");
            for p in parts {
                match &p.kind {
                    ExprKind::StringLit(s) => tpl.push_str(&escape_template(s)),
                    _ => {
                        tpl.push_str("${");
                        tpl.push_str(&emit_expr(p, locals, struct_names, in_block));
                        tpl.push('}');
                    }
                }
            }
            tpl.push('`');
            tpl
        }
    }
}

fn emit_expr(
    expr: &Expr,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    in_block: bool,
) -> String {
    match &expr.kind {
        ExprKind::Number(n) => n.to_string(),
        ExprKind::StringLit(s) => format!("\"{}\"", escape_double_quoted(s)),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Ident(name) => var_ref(name, locals),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => {
            format!("(-{})", emit_expr(inner, locals, struct_names, in_block))
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => {
            format!("(!{})", emit_expr(inner, locals, struct_names, in_block))
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            let call_js = emit_call_expr(module, action, args, locals, struct_names, in_block);
            if module == "list" {
                call_js
            } else {
                format!("(await {call_js})")
            }
        }
        ExprKind::FnCall { name, args } => {
            if args.is_empty() && struct_names.contains(name) {
                format!("_default_{name}()")
            } else {
                let emitted_args = args
                    .iter()
                    .map(|a| emit_expr(a, locals, struct_names, in_block))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("_fn_{name}({emitted_args})")
            }
        }
        ExprKind::StructLit { fields, .. } => {
            if fields.is_empty() {
                "({})".to_string()
            } else {
                let emitted = fields
                    .iter()
                    .map(|(fname, fval)| {
                        format!(
                            "{fname}: {}",
                            emit_expr(fval, locals, struct_names, in_block)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({{ {emitted} }})")
            }
        }
        ExprKind::FieldAccess { target, field } => {
            format!(
                "{}.{field}",
                emit_expr(target, locals, struct_names, in_block)
            )
        }
        ExprKind::ListLit(elems) => {
            let emitted = elems
                .iter()
                .map(|e| emit_expr(e, locals, struct_names, in_block))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{emitted}]")
        }
        ExprKind::Index { target, index } => {
            format!(
                "_list.get({}, {})",
                emit_expr(target, locals, struct_names, in_block),
                emit_expr(index, locals, struct_names, in_block)
            )
        }
        ExprKind::Binary { left, op, right } => {
            let op_js = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Mod => "%",
                BinOp::EqEq => "===",
                BinOp::NotEq => "!==",
                BinOp::Lt => "<",
                BinOp::LtEq => "<=",
                BinOp::Gt => ">",
                BinOp::GtEq => ">=",
                BinOp::Or => "||",
                BinOp::And => "&&",
            };
            format!(
                "({} {op_js} {})",
                emit_expr(left, locals, struct_names, in_block),
                emit_expr(right, locals, struct_names, in_block)
            )
        }
    }
}

fn escape_double_quoted(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn escape_template(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace("${", "\\${")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

const RUNTIME_JS: &str = r#"import { createInterface } from "node:readline";
import { stdin, stdout } from "node:process";

const _rl = createInterface({ input: stdin, output: stdout, terminal: Boolean(stdin.isTTY) });
const _lineQueue = [];
const _lineWaiters = [];
let _rlClosed = false;

_rl.on("line", (line) => {
  if (_lineWaiters.length > 0) {
    _lineWaiters.shift().resolve(line);
  } else {
    _lineQueue.push(line);
  }
});
_rl.on("close", () => {
  _rlClosed = true;
  while (_lineWaiters.length > 0) {
    _lineWaiters.shift().resolve("");
  }
});

function _question(prompt = "", signal) {
  if (signal?.aborted) {
    return Promise.resolve("");
  }
  if (prompt) stdout.write(prompt);
  if (_lineQueue.length > 0) {
    return Promise.resolve(_lineQueue.shift());
  }
  if (_rlClosed) {
    return Promise.resolve("");
  }
  return new Promise((resolve) => {
    const waiter = {
      resolve: (line) => {
        if (signal && onAbort) {
          signal.removeEventListener("abort", onAbort);
        }
        resolve(line);
      },
    };
    const onAbort = signal
      ? () => {
          const idx = _lineWaiters.indexOf(waiter);
          if (idx !== -1) _lineWaiters.splice(idx, 1);
          resolve("");
        }
      : null;
    if (signal && onAbort) {
      signal.addEventListener("abort", onAbort, { once: true });
    }
    _lineWaiters.push(waiter);
  });
}

const _console = {
  async print(...args) { stdout.write(args.join("")); },
  async printLine(...args) { console.log(args.join("")); },
  async read(prompt = "", signal) { return (await _question(prompt, signal)).trim(); },
  async readNum(prompt = "", signal) {
    while (true) {
      if (signal?.aborted) return 0;
      const line = await _question(prompt, signal);
      if (signal?.aborted) return 0;
      const raw = line.trim().replace(",", ".");
      const n = Number(raw);
      if (raw !== "" && !Number.isNaN(n)) return n;
      console.log("Invalid number, try again.");
    }
  },
  async readChar(prompt = "", signal) {
    const raw = (await _question(prompt, signal)).trim();
    return raw[0] ?? "";
  },
  async readBool(prompt = "", signal) {
    while (true) {
      if (signal?.aborted) return false;
      const line = await _question(prompt, signal);
      if (signal?.aborted) return false;
      const raw = line.trim().toLowerCase();
      if (["y", "yes", "s", "sim", "true", "1"].includes(raw)) return true;
      if (["n", "no", "nao", "não", "false", "0"].includes(raw)) return false;
      console.log("Invalid option, use y/n.");
    }
  },
  async readKey(prompt = "", signal) {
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
        if (key === "\u0003") process.exit(0);
        resolve(key);
      };
      if (signal) {
        signal.addEventListener("abort", onAbort, { once: true });
      }
      stdin.on("data", onData);
    });
  },
  close() { _rl.close(); },
};

const _list = {
  get(arr, idx) {
    if (!Number.isInteger(idx) || idx < 0 || idx >= arr.length) {
      throw new RangeError(`List index out of bounds: ${idx} (length ${arr.length})`);
    }
    return arr[idx];
  },
  set(arr, idx, val) {
    if (!Number.isInteger(idx) || idx < 0 || idx >= arr.length) {
      throw new RangeError(`List index out of bounds: ${idx} (length ${arr.length})`);
    }
    arr[idx] = val;
  },
  len(arr) { return arr.length; },
  push(arr, val) { arr.push(val); },
  pop(arr) {
    if (arr.length === 0) {
      throw new RangeError("Cannot pop from empty list");
    }
    return arr.pop();
  },
  clear(arr) { arr.length = 0; },
  slice(arr, start, end) { return arr.slice(start, end); },
  concat(a, b) { return a.concat(b); },
};
"#;
