use std::collections::HashSet;
use crate::lexer::Span;
use crate::parser::ast::*;
use crate::semantic::SemanticContext;

pub fn generate(program: &Program, ctx: &SemanticContext) -> String {
    generate_for_target(program, ctx, crate::Target::Node)
}

pub fn generate_for_target(
    program: &Program,
    ctx: &SemanticContext,
    target: crate::Target,
) -> String {
    let usage = RuntimeUsage::scan(program);
    let mut out = String::new();

    // Runtime modular (tree-shaking) conforme alvo (`node` | `web`)
    let runtime = emit_runtime(&usage, target);
    if !runtime.is_empty() {
        out.push_str(&runtime);
        out.push('\n');
    }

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
            TopLevelItem::VarsBlock(_)
            | TopLevelItem::FnDef(_)
            | TopLevelItem::StructDef(_)
            | TopLevelItem::Import { .. } => {}
        }
    }
    let empty_locals = HashSet::new();
    for (target, expr) in formulas {
        out.push_str(&format!(
            "  get {target}() {{ return {}; }},\n",
            emit_expr(expr, &empty_locals, &struct_names, ctx, false)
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
                    ctx,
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
                    ctx,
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
    let needs_entry = usage.has_entry_stmts
        || (target == crate::Target::Node && usage.uses_console_read);
    if needs_entry {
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
                    ctx,
                ));
            }
        }
        if target == crate::Target::Node && usage.uses_console_read {
            out.push_str("  _console.close();\n");
        }
        out.push_str("}\n\n");
        out.push_str("await _entry();\n");
    }

    if target == crate::Target::Web {
        let mut block_names: Vec<&str> = program
            .items
            .iter()
            .filter_map(|item| match item {
                TopLevelItem::Block(b) => Some(b.name.as_str()),
                _ => None,
            })
            .collect();
        block_names.sort_unstable();

        let mut fn_names: Vec<&str> = program
            .items
            .iter()
            .filter_map(|item| match item {
                TopLevelItem::FnDef(f) if f.name != "state" => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        fn_names.sort_unstable();

        if needs_entry {
            out.push('\n');
        }

        if block_names.is_empty() {
            out.push_str("export const load = {};\n\n");
            out.push_str("export const kill = {};\n\n");
        } else {
            out.push_str("export const load = {\n");
            for name in &block_names {
                out.push_str(&format!("  {name}: (...args) => _block_{name}(...args),\n"));
            }
            out.push_str("};\n\n");

            out.push_str("export const kill = {\n");
            for name in &block_names {
                out.push_str(&format!(
                    "  {name}: () => {{ _active.get(\"{name}\")?.abort(); _active.delete(\"{name}\"); }},\n"
                ));
            }
            out.push_str("};\n\n");
        }

        if fn_names.is_empty() {
            out.push_str("export { state };\n");
        } else {
            let mut exports = vec!["state".to_string()];
            for name in &fn_names {
                exports.push(format!("_fn_{name} as {name}"));
            }
            out.push_str(&format!("export {{ {} }};\n", exports.join(", ")));
        }
    }

    out
}

#[derive(Debug, Default)]
struct RuntimeUsage {
    uses_console_print: bool,
    uses_console_read: bool,
    uses_console_read_key: bool,
    uses_list: bool,
    uses_map: bool,
    uses_math: bool,
    uses_text: bool,
    uses_json: bool,
    uses_convert: bool,
    uses_file: bool,
    uses_time: bool,
    uses_http: bool,
    uses_dom: bool,
    has_entry_stmts: bool,
}

impl RuntimeUsage {
    fn scan(program: &Program) -> Self {
        let mut usage = Self::default();
        for item in &program.items {
            match item {
                TopLevelItem::Import { .. } => {}
                TopLevelItem::VarsBlock(decls) => {
                    for decl in decls {
                        usage.scan_type(&decl.var_type);
                    }
                }
                TopLevelItem::StructDef(def) => {
                    for field in &def.fields {
                        usage.scan_type(&field.var_type);
                    }
                }
                TopLevelItem::FnDef(f) => {
                    for param in &f.params {
                        usage.scan_type(&param.var_type);
                    }
                    usage.scan_type(&f.return_type);
                    for stmt in &f.body {
                        usage.scan_stmt(stmt);
                    }
                }
                TopLevelItem::Block(block) => {
                    for param in &block.params {
                        usage.scan_type(&param.var_type);
                    }
                    for stmt in &block.body {
                        usage.scan_stmt(stmt);
                    }
                }
                TopLevelItem::Stmt(stmt) => {
                    usage.has_entry_stmts = true;
                    usage.scan_stmt(stmt);
                }
            }
        }
        usage
    }

    fn scan_type(&mut self, ty: &VarType) {
        match ty {
            VarType::List(inner) => self.scan_type(inner),
            VarType::Map(k, v) => {
                self.uses_map = true;
                self.scan_type(k);
                self.scan_type(v);
            }
            VarType::Num | VarType::Text | VarType::Char | VarType::Bool | VarType::Struct(_) => {}
        }
    }

    fn record_call(&mut self, module: &str, action: &str) {
        match (module, action) {
            ("console", "print" | "printLine") => self.uses_console_print = true,
            ("console", "readKey") => {
                self.uses_console_read = true;
                self.uses_console_read_key = true;
            }
            ("console", "read" | "readNum" | "readChar" | "readBool") => {
                self.uses_console_read = true;
            }
            ("list", _) => self.uses_list = true,
            ("map", _) => self.uses_map = true,
            ("math", _) => self.uses_math = true,
            ("text", _) => self.uses_text = true,
            ("json", _) => self.uses_json = true,
            ("convert", _) => self.uses_convert = true,
            ("file", _) => self.uses_file = true,
            ("time", _) => self.uses_time = true,
            ("http", _) => self.uses_http = true,
            ("dom", _) => self.uses_dom = true,
            _ => {}
        }
    }

    fn scan_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::LocalVars { decls, .. } => {
                for decl in decls {
                    self.scan_type(&decl.var_type);
                }
            }
            Stmt::Attribute { value, .. } => self.scan_expr(value),
            Stmt::AttributeIndex { index, value, .. } => {
                self.uses_list = true;
                self.scan_expr(index);
                self.scan_expr(value);
            }
            Stmt::AttributePath { steps, value, .. } => {
                for step in steps {
                    if let AccessStep::Index(idx) = step {
                        self.uses_list = true;
                        self.scan_expr(idx);
                    }
                }
                self.scan_expr(value);
            }
            Stmt::LetFormula { expr, .. } => self.scan_expr(expr),
            Stmt::Load { args, .. } => {
                for arg in args {
                    self.scan_expr(arg);
                }
            }
            Stmt::Kill { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Call {
                module,
                action,
                args,
                ..
            } => {
                self.record_call(module, action);
                self.scan_call_args(args);
            }
            Stmt::Pipe { steps, .. } => {
                for step in steps {
                    self.scan_stmt(step);
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                self.scan_condition(condition);
                for s in then_body {
                    self.scan_stmt(s);
                }
                if let Some(else_stmts) = else_body {
                    for s in else_stmts {
                        self.scan_stmt(s);
                    }
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.scan_condition(condition);
                for s in body {
                    self.scan_stmt(s);
                }
            }
            Stmt::For { source, body, .. } => {
                match source {
                    ForSource::Range { start, end } => {
                        self.scan_expr(start);
                        self.scan_expr(end);
                    }
                    ForSource::Iterable(expr) => self.scan_expr(expr),
                }
                for s in body {
                    self.scan_stmt(s);
                }
            }
            Stmt::Return { value, .. } | Stmt::Throw { value, .. } => {
                self.scan_expr(value);
            }
            Stmt::TryCatch {
                try_body,
                catch_body,
                ..
            } => {
                for s in try_body {
                    self.scan_stmt(s);
                }
                for s in catch_body {
                    self.scan_stmt(s);
                }
            }
        }
    }

    fn scan_condition(&mut self, cond: &Condition) {
        match cond {
            Condition::Expr(e) => self.scan_expr(e),
            Condition::Distributed { value, .. } => self.scan_expr(value),
        }
    }

    fn scan_call_args(&mut self, args: &[CallArg]) {
        for arg in args {
            match arg {
                CallArg::Expr(e) => self.scan_expr(e),
                CallArg::Interpolated(parts) => {
                    for p in parts {
                        self.scan_expr(p);
                    }
                }
            }
        }
    }

    fn scan_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Number(_)
            | ExprKind::StringLit(_)
            | ExprKind::Bool(_)
            | ExprKind::Ident(_) => {}
            ExprKind::Unary { expr: inner, .. } => self.scan_expr(inner),
            ExprKind::Binary { left, right, .. } => {
                self.scan_expr(left);
                self.scan_expr(right);
            }
            ExprKind::Call {
                module,
                action,
                args,
            } => {
                self.record_call(module, action);
                self.scan_call_args(args);
            }
            ExprKind::FnCall { args, .. } | ExprKind::ListLit(args) => {
                for arg in args {
                    self.scan_expr(arg);
                }
            }
            ExprKind::MapLit(entries) => {
                self.uses_map = true;
                for (k, v) in entries {
                    self.scan_expr(k);
                    self.scan_expr(v);
                }
            }
            ExprKind::Index { target, index } => {
                self.uses_list = true;
                self.scan_expr(target);
                self.scan_expr(index);
            }
            ExprKind::StructLit { fields, .. } => {
                for (_, val) in fields {
                    self.scan_expr(val);
                }
            }
            ExprKind::FieldAccess { target, .. } => self.scan_expr(target),
        }
    }
}

fn emit_runtime(usage: &RuntimeUsage, target: crate::Target) -> String {
    let mut parts: Vec<String> = Vec::new();

    // Imports Node.js emitidos apenas quando estritamente necessários
    if target == crate::Target::Node {
        let mut imports = Vec::new();
        if usage.uses_console_read {
            imports.push("import { createInterface } from \"node:readline\";");
            imports.push("import { stdin, stdout } from \"node:process\";");
        }
        if usage.uses_file {
            imports.push("import { readFile, writeFile, appendFile, access } from \"node:fs/promises\";");
        }
        if !imports.is_empty() {
            parts.push(imports.join("\n"));
        }
    }

    // Módulo _console conforme alvo e uso real
    match target {
        crate::Target::Node => {
            if usage.uses_console_read {
                let mut console_js = String::from(RUNTIME_READLINE_JS);
                if usage.uses_console_read_key {
                    console_js.push_str(RUNTIME_CONSOLE_READ_KEY_JS);
                }
                console_js.push_str("  close() { _rl.close(); },\n};");
                parts.push(console_js);
            } else if usage.uses_console_print {
                parts.push(RUNTIME_CONSOLE_NODE_LIGHT_JS.to_string());
            }
        }
        crate::Target::Web => {
            if usage.uses_console_print {
                parts.push(RUNTIME_CONSOLE_WEB_JS.to_string());
            }
        }
    }

    if usage.uses_list {
        parts.push(RUNTIME_LIST_JS.to_string());
    }
    if usage.uses_map {
        parts.push(RUNTIME_MAP_JS.to_string());
    }
    if usage.uses_math {
        parts.push(RUNTIME_MATH_JS.to_string());
    }
    if usage.uses_text {
        parts.push(RUNTIME_TEXT_JS.to_string());
    }
    if usage.uses_json {
        parts.push(RUNTIME_JSON_JS.to_string());
    }
    if usage.uses_convert {
        parts.push(RUNTIME_CONVERT_JS.to_string());
    }
    if target == crate::Target::Node && usage.uses_file {
        parts.push(RUNTIME_FILE_JS.to_string());
    }
    if usage.uses_time {
        parts.push(RUNTIME_TIME_JS.to_string());
    }
    if usage.uses_http {
        parts.push(RUNTIME_HTTP_JS.to_string());
    }
    if usage.uses_dom {
        parts.push(RUNTIME_DOM_JS.to_string());
    }

    if parts.is_empty() {
        String::new()
    } else {
        let mut out = parts.join("\n\n");
        out.push('\n');
        out
    }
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
        VarType::Map(_, _) => "new Map()".to_string(),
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

fn is_sync_call(module: &str, action: &str) -> bool {
    matches!(module, "list" | "map" | "math" | "text" | "json" | "convert")
        || (module == "time" && action == "now")
        || (module == "dom" && !matches!(action, "waitEvent" | "waitClick"))
}

fn is_abortable_call(module: &str, action: &str) -> bool {
    (module == "console"
        && matches!(
            action,
            "read" | "readNum" | "readChar" | "readBool" | "readKey"
        ))
        || (module == "file" && matches!(action, "read" | "write" | "append" | "exists"))
        || (module == "time" && action == "sleep")
        || (module == "http" && matches!(action, "get" | "post" | "postJson"))
        || (module == "dom" && matches!(action, "waitEvent" | "waitClick"))
}

fn condition_contains_call(cond: &Condition) -> bool {
    match cond {
        Condition::Expr(e) => expr_contains_call(e),
        Condition::Distributed { value, .. } => expr_contains_call(value),
    }
}

fn expr_contains_call(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            if is_sync_call(module, action) {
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
        ExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_contains_call(k) || expr_contains_call(v)),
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

fn emit_json_schema(ty: &VarType, ctx: &SemanticContext) -> String {
    match ty {
        VarType::Num => "{ kind: \"num\" }".to_string(),
        VarType::Text => "{ kind: \"text\" }".to_string(),
        VarType::Char => "{ kind: \"char\" }".to_string(),
        VarType::Bool => "{ kind: \"bool\" }".to_string(),
        VarType::List(inner) => {
            format!("{{ kind: \"list\", item: {} }}", emit_json_schema(inner, ctx))
        }
        VarType::Map(_, val) => {
            format!("{{ kind: \"map\", value: {} }}", emit_json_schema(val, ctx))
        }
        VarType::Struct(name) => {
            let fields_js = ctx
                .symbols
                .structs
                .get(name)
                .map(|info| {
                    info.fields
                        .iter()
                        .map(|(fname, fty)| format!("{fname}: {}", emit_json_schema(fty, ctx)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let name_escaped = escape_double_quoted(name);
            if fields_js.is_empty() {
                format!("{{ kind: \"struct\", name: \"{name_escaped}\", fields: {{}} }}")
            } else {
                format!(
                    "{{ kind: \"struct\", name: \"{name_escaped}\", fields: {{ {fields_js} }} }}"
                )
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_call_expr(
    module: &str,
    action: &str,
    args: &[CallArg],
    span: Span,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
    in_block: bool,
) -> String {
    let mut emitted = args
        .iter()
        .map(|a| emit_call_arg(a, locals, struct_names, ctx, in_block))
        .collect::<Vec<_>>();
    if module == "json" && action == "parse" {
        let raw_js = emitted.into_iter().next().unwrap_or_default();
        let schema_js = ctx
            .json_parse_types
            .get(&(span.start, span.end))
            .map(|ty| emit_json_schema(ty, ctx))
            .unwrap_or_else(|| "{ kind: \"unknown\" }".to_string());
        return format!("_json.parse({raw_js}, {schema_js})");
    }
    if in_block && is_abortable_call(module, action) {
        if module == "console" && emitted.is_empty() {
            emitted.push("\"\"".to_string());
        }
        emitted.push("_ctrl.signal".to_string());
    }
    let joined = emitted.join(", ");
    format!("_{module}.{action}({joined})")
}

#[allow(clippy::too_many_arguments)]
fn emit_stmt(
    stmt: &Stmt,
    current_block: &str,
    in_block: bool,
    indent: usize,
    loop_counter: &mut usize,
    locals: &mut HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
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
                emit_expr(value, locals, struct_names, ctx, in_block)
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
            let idx_js = emit_expr(index, locals, struct_names, ctx, in_block);
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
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
                        let idx_js = emit_expr(idx, locals, struct_names, ctx, in_block);
                        base = format!("_list.get({base}, {idx_js})");
                    }
                }
            }
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            let mut out = match last {
                AccessStep::Field(f) => format!("{pad}{base}.{f} = {val_js};\n"),
                AccessStep::Index(idx) => {
                    if expr_contains_call(idx) {
                        has_async = true;
                    }
                    let idx_js = emit_expr(idx, locals, struct_names, ctx, in_block);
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
                .map(|a| emit_expr(a, locals, struct_names, ctx, in_block))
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
            span,
        } => {
            let call_js = emit_call_expr(
                module,
                action,
                args,
                *span,
                locals,
                struct_names,
                ctx,
                in_block,
            );
            if is_sync_call(module, action) {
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
                    ctx,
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
            let cond_js = emit_condition(condition, locals, struct_names, ctx, in_block);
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
                    ctx,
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
                        ctx,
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
                emit_condition(condition, locals, struct_names, ctx, in_block)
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
                    ctx,
                ));
            }
            out.push_str(&format!("{pad}}}\n"));
            if in_block && condition_contains_call(condition) {
                out.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out
        }
        Stmt::For {
            var,
            source,
            body,
            ..
        } => match source {
            ForSource::Range { start, end } => {
                let start_js = emit_expr(start, locals, struct_names, ctx, in_block);
                let end_js = emit_expr(end, locals, struct_names, ctx, in_block);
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
                        ctx,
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
                let expr_js = emit_expr(expr, locals, struct_names, ctx, in_block);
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
                        ctx,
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
                emit_expr(value, locals, struct_names, ctx, in_block)
            )
        }
        Stmt::Throw { value, .. } => {
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            if in_block && expr_contains_call(value) {
                let id = *loop_counter;
                *loop_counter += 1;
                format!(
                    "{pad}const _throw_{id} = {val_js};\n{pad}if (_ctrl.signal.aborted) return;\n{pad}throw new Error(_throw_{id});\n"
                )
            } else {
                format!("{pad}throw new Error({val_js});\n")
            }
        }
        Stmt::TryCatch {
            try_body,
            err_var,
            catch_body,
            ..
        } => {
            let id = *loop_counter;
            *loop_counter += 1;
            let inner_pad = "  ".repeat(indent + 1);
            let mut out = format!("{pad}try {{\n");
            for s in try_body {
                out.push_str(&emit_stmt(
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                ));
            }
            out.push_str(&format!("{pad}}} catch (_raw_err_{id}) {{\n"));
            if in_block {
                out.push_str(&format!("{inner_pad}if (_ctrl.signal.aborted) return;\n"));
            }
            out.push_str(&format!(
                "{inner_pad}const _local_{err_var} = (_raw_err_{id} instanceof Error ? _raw_err_{id}.message : String(_raw_err_{id}));\n"
            ));
            let inserted = locals.insert(err_var.clone());
            for s in catch_body {
                out.push_str(&emit_stmt(
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                ));
            }
            if inserted {
                locals.remove(err_var);
            }
            out.push_str(&format!("{pad}}}\n"));
            out
        }
    }
}

fn emit_condition(
    cond: &Condition,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
    in_block: bool,
) -> String {
    match cond {
        Condition::Expr(e) => emit_expr(e, locals, struct_names, ctx, in_block),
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
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            format!("({left_ref} {op_js} {val_js}) {logic_js} ({right_ref} {op_js} {val_js})")
        }
    }
}

fn emit_call_arg(
    arg: &CallArg,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
    in_block: bool,
) -> String {
    match arg {
        CallArg::Expr(e) => emit_expr(e, locals, struct_names, ctx, in_block),
        CallArg::Interpolated(parts) => {
            let mut tpl = String::from("`");
            for p in parts {
                match &p.kind {
                    ExprKind::StringLit(s) => tpl.push_str(&escape_template(s)),
                    _ => {
                        tpl.push_str("${");
                        tpl.push_str(&emit_expr(p, locals, struct_names, ctx, in_block));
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
    ctx: &SemanticContext,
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
            format!(
                "(-{})",
                emit_expr(inner, locals, struct_names, ctx, in_block)
            )
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => {
            format!(
                "(!{})",
                emit_expr(inner, locals, struct_names, ctx, in_block)
            )
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            let call_js = emit_call_expr(
                module,
                action,
                args,
                expr.span,
                locals,
                struct_names,
                ctx,
                in_block,
            );
            if is_sync_call(module, action) {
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
                    .map(|a| emit_expr(a, locals, struct_names, ctx, in_block))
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
                            emit_expr(fval, locals, struct_names, ctx, in_block)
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
                emit_expr(target, locals, struct_names, ctx, in_block)
            )
        }
        ExprKind::ListLit(elems) => {
            let emitted = elems
                .iter()
                .map(|e| emit_expr(e, locals, struct_names, ctx, in_block))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{emitted}]")
        }
        ExprKind::MapLit(entries) => {
            if entries.is_empty() {
                "new Map()".to_string()
            } else {
                let emitted = entries
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "[{}, {}]",
                            emit_expr(k, locals, struct_names, ctx, in_block),
                            emit_expr(v, locals, struct_names, ctx, in_block)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("new Map([{emitted}])")
            }
        }
        ExprKind::Index { target, index } => {
            format!(
                "_list.get({}, {})",
                emit_expr(target, locals, struct_names, ctx, in_block),
                emit_expr(index, locals, struct_names, ctx, in_block)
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
                emit_expr(left, locals, struct_names, ctx, in_block),
                emit_expr(right, locals, struct_names, ctx, in_block)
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

const RUNTIME_READLINE_JS: &str = r#"const _rl = createInterface({ input: stdin, output: stdout, terminal: Boolean(stdin.isTTY) });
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
  async print(...args) { stdout.write(args.map(String).join("")); },
  async printLine(...args) { console.log(args.map(String).join("")); },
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
"#;

const RUNTIME_CONSOLE_READ_KEY_JS: &str = r#"  async readKey(prompt = "", signal) {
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
"#;

const RUNTIME_CONSOLE_NODE_LIGHT_JS: &str = r#"const _console = {
  print(...args) { process.stdout.write(args.map(String).join("")); },
  printLine(...args) { console.log(args.map(String).join("")); },
  close() {},
};"#;

const RUNTIME_CONSOLE_WEB_JS: &str = r#"const _console = {
  print(...args) { console.log(args.map(String).join("")); },
  printLine(...args) { console.log(args.map(String).join("")); },
  close() {},
};"#;

const RUNTIME_LIST_JS: &str = r#"const _list = {
  get(arr, idx) {
    if (arr instanceof Map) {
      if (!arr.has(idx)) {
        throw new RangeError(`Map key not found: ${String(idx)}`);
      }
      return arr.get(idx);
    }
    if (!Number.isInteger(idx) || idx < 0 || idx >= arr.length) {
      throw new RangeError(`List index out of bounds: ${idx} (length ${arr.length})`);
    }
    return arr[idx];
  },
  set(arr, idx, val) {
    if (arr instanceof Map) { arr.set(idx, val); return; }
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
  removeAt(arr, idx) {
    if (!Number.isInteger(idx) || idx < 0 || idx >= arr.length) {
      throw new RangeError(`List index out of bounds: ${idx} (length ${arr.length})`);
    }
    return arr.splice(idx, 1)[0];
  },
  clear(arr) { arr.length = 0; },
  slice(arr, start, end) { return arr.slice(start, end); },
  concat(a, b) { return a.concat(b); },
};"#;

const RUNTIME_MAP_JS: &str = r#"const _map = {
  get(m, k) {
    if (!m.has(k)) {
      throw new RangeError(`Map key not found: ${String(k)}`);
    }
    return m.get(k);
  },
  set(m, k, v) { m.set(k, v); },
  remove(m, k) { return m.delete(k); },
  clear(m) { m.clear(); },
  len(m) { return m.size; },
  has(m, k) { return m.has(k); },
  getOr(m, k, fallback) { return m.has(k) ? m.get(k) : fallback; },
  keys(m) { return Array.from(m.keys()); },
  values(m) { return Array.from(m.values()); },
};"#;

const RUNTIME_MATH_JS: &str = r#"const _math = {
  abs(x) { return Math.abs(x); },
  floor(x) { return Math.floor(x); },
  ceil(x) { return Math.ceil(x); },
  round(x) { return Math.round(x); },
  sqrt(x) { return Math.sqrt(x); },
  min(a, b) { return Math.min(a, b); },
  max(a, b) { return Math.max(a, b); },
  pow(base, exp) { return Math.pow(base, exp); },
};"#;

const RUNTIME_TEXT_JS: &str = r#"const _text = {
  len(s) { return s.length; },
  upper(s) { return s.toUpperCase(); },
  lower(s) { return s.toLowerCase(); },
  trim(s) { return s.trim(); },
  contains(s, sub) { return s.includes(sub); },
  replace(s, from, to) { return s.replaceAll(from, to); },
  split(s, sep) { return s.split(sep); },
  join(parts, sep) { return parts.join(sep); },
};"#;

const RUNTIME_JSON_JS: &str = r#"function _validateJsonSchema(val, schema, path = "$") {
  switch (schema.kind) {
    case "num":
      if (typeof val !== "number" || !Number.isFinite(val)) {
        throw new TypeError(`JSON schema mismatch at ${path}: expected finite num, got ${typeof val}`);
      }
      return val;
    case "text":
      if (typeof val !== "string") {
        throw new TypeError(`JSON schema mismatch at ${path}: expected text, got ${typeof val}`);
      }
      return val;
    case "char":
      if (typeof val !== "string" || val.length > 1) {
        throw new TypeError(`JSON schema mismatch at ${path}: expected char (string length <= 1), got ${JSON.stringify(val)}`);
      }
      return val;
    case "bool":
      if (typeof val !== "boolean") {
        throw new TypeError(`JSON schema mismatch at ${path}: expected bool, got ${typeof val}`);
      }
      return val;
    case "list": {
      if (!Array.isArray(val)) {
        throw new TypeError(`JSON schema mismatch at ${path}: expected list (array), got ${val === null ? "null" : typeof val}`);
      }
      const out = new Array(val.length);
      for (let i = 0; i < val.length; i++) {
        out[i] = _validateJsonSchema(val[i], schema.item, `${path}[${i}]`);
      }
      return out;
    }
    case "map": {
      if (val === null || typeof val !== "object" || Array.isArray(val)) {
        throw new TypeError(`JSON schema mismatch at ${path}: expected map (object), got ${val === null ? "null" : Array.isArray(val) ? "array" : typeof val}`);
      }
      const out = new Map();
      for (const [k, v] of Object.entries(val)) {
        out.set(k, _validateJsonSchema(v, schema.value, `${path}.${k}`));
      }
      return out;
    }
    case "struct": {
      if (val === null || typeof val !== "object" || Array.isArray(val)) {
        throw new TypeError(`JSON schema mismatch at ${path}: expected struct ${schema.name} (object), got ${val === null ? "null" : Array.isArray(val) ? "array" : typeof val}`);
      }
      const out = {};
      for (const [field, fieldSchema] of Object.entries(schema.fields)) {
        if (!Object.prototype.hasOwnProperty.call(val, field)) {
          throw new TypeError(`JSON schema mismatch at ${path}: missing required field '${field}' for struct ${schema.name}`);
        }
        out[field] = _validateJsonSchema(val[field], fieldSchema, `${path}.${field}`);
      }
      return out;
    }
    default:
      throw new TypeError(`Unknown JSON schema kind at ${path}: ${schema.kind}`);
  }
}

const _json = {
  stringify(val) {
    return JSON.stringify(val, (_, v) => (v instanceof Map ? Object.fromEntries(v) : v));
  },
  parse(raw, schema) {
    const parsed = JSON.parse(raw);
    return _validateJsonSchema(parsed, schema);
  },
};"#;

const RUNTIME_CONVERT_JS: &str = r#"const _convert = {
  toText(val) { return String(val); },
  toNum(val) {
    if (typeof val === "boolean") return val ? 1 : 0;
    const trimmed = String(val).trim();
    if (trimmed.length === 0) {
      throw new Error("convert:toNum: string vazia não é um número válido");
    }
    const n = Number(trimmed.replace(",", "."));
    if (!Number.isFinite(n)) {
      throw new Error(`convert:toNum: valor numérico inválido: "${trimmed}"`);
    }
    return n;
  },
  toBool(val) {
    if (typeof val === "number") {
      return !Number.isNaN(val) && val !== 0;
    }
    const normalized = String(val).trim().toLowerCase();
    if (["true", "1", "s", "sim", "y", "yes"].includes(normalized)) return true;
    if (["false", "0", "n", "nao", "não", "no"].includes(normalized)) return false;
    throw new Error(`convert:toBool: valor booleano inválido: "${normalized}"`);
  },
};"#;

const RUNTIME_FILE_JS: &str = r#"const _file = {
  async read(path, signal) {
    if (signal?.aborted) return "";
    try {
      return await readFile(path, { encoding: "utf8", signal: signal ?? undefined });
    } catch (e) {
      if (signal?.aborted) return "";
      throw e;
    }
  },
  async write(path, content, signal) {
    if (signal?.aborted) return;
    try {
      await writeFile(path, content, { encoding: "utf8", signal: signal ?? undefined });
    } catch (e) {
      if (signal?.aborted) return;
      throw e;
    }
  },
  async append(path, content, signal) {
    if (signal?.aborted) return;
    try {
      await appendFile(path, content, { encoding: "utf8", signal: signal ?? undefined });
    } catch (e) {
      if (signal?.aborted) return;
      throw e;
    }
  },
  async exists(path, signal) {
    if (signal?.aborted) return false;
    try {
      await access(path);
      return true;
    } catch {
      return false;
    }
  },
};"#;

const RUNTIME_TIME_JS: &str = r#"const _time = {
  now() { return Date.now(); },
  sleep(ms, signal) {
    if (signal?.aborted) return Promise.resolve();
    return new Promise((resolve) => {
      const onAbort = () => {
        clearTimeout(timer);
        resolve();
      };
      const timer = setTimeout(() => {
        if (signal) signal.removeEventListener("abort", onAbort);
        resolve();
      }, ms);
      if (signal) {
        signal.addEventListener("abort", onAbort, { once: true });
      }
    });
  },
};"#;

const RUNTIME_HTTP_JS: &str = r#"const _http = {
  async _request(url, options, signal) {
    if (signal?.aborted) return "";
    try {
      const res = await fetch(url, { ...options, signal: signal ?? undefined });
      if (signal?.aborted) return "";
      if (!res.ok) throw new Error(`HTTP ${res.status} ${res.statusText}`);
      const text = await res.text();
      if (signal?.aborted) return "";
      return text;
    } catch (e) {
      if (signal?.aborted) return "";
      throw e;
    }
  },
  get(url, signal) {
    return _http._request(url, { method: "GET" }, signal);
  },
  post(url, body, signal) {
    return _http._request(
      url,
      {
        method: "POST",
        headers: { "Content-Type": "text/plain; charset=utf-8" },
        body,
      },
      signal,
    );
  },
  postJson(url, body, signal) {
    return _http._request(
      url,
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body,
      },
      signal,
    );
  },
};"#;

const RUNTIME_DOM_JS: &str = r#"const _domCssSet = new Set();
const _domCssMap = new Map();

const _dom = {
  setHtml(sel, html) {
    const el = document.querySelector(String(sel));
    if (el) el.innerHTML = String(html);
  },
  setText(sel, val) {
    const el = document.querySelector(String(sel));
    if (el) el.textContent = String(val);
  },
  appendHtml(sel, html) {
    const el = document.querySelector(String(sel));
    if (el) el.insertAdjacentHTML("beforeend", String(html));
  },
  appendCss(css) {
    const text = String(css);
    if (_domCssSet.has(text)) return;
    _domCssSet.add(text);
    const style = document.createElement("style");
    style.textContent = text;
    document.head.appendChild(style);
  },
  setCss(id, css) {
    const key = String(id);
    let style = _domCssMap.get(key);
    if (!style) {
      const safeKey =
        typeof CSS !== "undefined" && typeof CSS.escape === "function"
          ? CSS.escape(key)
          : key.replace(/["\\]/g, "\\$&");
      style = document.head.querySelector(`style[data-trix-css="${safeKey}"]`);
      if (!style) {
        style = document.createElement("style");
        style.setAttribute("data-trix-css", key);
        document.head.appendChild(style);
      }
      _domCssMap.set(key, style);
    }
    style.textContent = String(css);
  },
  remove(sel) {
    const el = document.querySelector(String(sel));
    if (el) el.remove();
  },
  value(sel) {
    const el = document.querySelector(String(sel));
    return el && "value" in el ? String(el.value ?? "") : "";
  },
  setValue(sel, val) {
    const el = document.querySelector(String(sel));
    if (el && "value" in el) el.value = String(val);
  },
  addClass(sel, cls) {
    const el = document.querySelector(String(sel));
    if (el) el.classList.add(String(cls));
  },
  removeClass(sel, cls) {
    const el = document.querySelector(String(sel));
    if (el) el.classList.remove(String(cls));
  },
  waitEvent(sel, ev, signal = null) {
    if (signal?.aborted) return Promise.resolve("");
    const selector = String(sel);
    const el = document.querySelector(selector);
    if (!el) return Promise.resolve("");
    return new Promise((resolve) => {
      const inner = new AbortController();
      let done = false;
      const cleanup = () => {
        if (signal) signal.removeEventListener("abort", onAbort);
      };
      const onAbort = () => {
        if (done) return;
        done = true;
        inner.abort();
        cleanup();
        resolve("");
      };
      const onEvent = () => {
        if (done) return;
        done = true;
        cleanup();
        resolve(selector);
      };
      if (signal) signal.addEventListener("abort", onAbort, { once: true });
      el.addEventListener(String(ev), onEvent, { signal: inner.signal, once: true });
    });
  },
  waitClick(selectors, signal = null) {
    if (signal?.aborted) return Promise.resolve("");
    return new Promise((resolve) => {
      const inner = new AbortController();
      let done = false;
      let attached = 0;
      const cleanup = () => {
        if (signal) signal.removeEventListener("abort", onAbort);
      };
      const onAbort = () => {
        if (done) return;
        done = true;
        inner.abort();
        cleanup();
        resolve("");
      };
      if (signal) signal.addEventListener("abort", onAbort, { once: true });
      for (const rawSel of selectors) {
        const sel = String(rawSel);
        const el = document.querySelector(sel);
        if (!el) continue;
        attached += 1;
        el.addEventListener(
          "click",
          () => {
            if (done) return;
            done = true;
            inner.abort();
            cleanup();
            resolve(sel);
          },
          { signal: inner.signal, once: true },
        );
      }
      if (attached === 0) {
        cleanup();
        resolve("");
      }
    });
  },
};"#;
