use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use crate::codegen::sourcemap::SourceMapBuilder;
use crate::lexer::Span;
use crate::parser::ast::*;
use crate::semantic::SemanticContext;

#[derive(Debug, Clone)]
pub struct GeneratedJs {
    pub code: String,
    pub source_map: Option<String>,
}

#[derive(Debug, Default)]
pub struct CodegenOptions<'a> {
    pub source_map: bool,
    pub generated_file: Option<String>,
    pub output_dir: Option<PathBuf>,
    pub loader_source_map: Option<&'a crate::loader::SourceMap>,
    pub wasm_bytes_base64: Option<String>,
    pub wasm_functions: Option<HashMap<String, bool>>,
    pub wasm_needs_oob_import: bool,
    pub wasm_bridge_preamble: Option<String>,
    pub wasm_fn_wrappers: Option<std::collections::HashMap<String, String>>,
}

pub fn generate(program: &Program, ctx: &SemanticContext) -> String {
    generate_for_target(program, ctx, crate::Target::Node)
}

pub fn generate_for_target(
    program: &Program,
    ctx: &SemanticContext,
    target: crate::Target,
) -> String {
    generate_with_options(program, ctx, target, &CodegenOptions::default()).code
}

pub fn generate_with_options<'a>(
    program: &Program,
    ctx: &SemanticContext,
    target: crate::Target,
    options: &CodegenOptions<'a>,
) -> GeneratedJs {
    let wasm_b64 = options
        .wasm_bytes_base64
        .as_deref()
        .filter(|s| !s.is_empty());
    let active_wasm_fns = wasm_b64.and(options.wasm_functions.as_ref());
    let active_wasm_wrappers = wasm_b64.and(options.wasm_fn_wrappers.as_ref());
    let usage = RuntimeUsage::scan(program, active_wasm_fns, active_wasm_wrappers);
    let generated_file = options
        .generated_file
        .clone()
        .unwrap_or_else(|| "output.mjs".to_string());
    let mut writer = CodeWriter::new(
        if options.source_map {
            Some(SourceMapBuilder::new(generated_file.clone()))
        } else {
            None
        },
        options.loader_source_map,
        options.output_dir.as_deref(),
    );

    // Runtime modular (tree-shaking) conforme alvo (`node` | `web`)
    let (node_imports, runtime_helpers) = emit_runtime(&usage, target);
    let mut emitted_imports = false;
    if !node_imports.is_empty() {
        writer.push_str(&node_imports);
        writer.push_str("\n");
        emitted_imports = true;
    }

    // Imports de módulos externos (`extern '<specifier>' as <alias>`) após imports `node:*`
    let mut seen_externs = HashSet::new();
    for item in &program.items {
        if let TopLevelItem::ExternBlock(ext) = item {
            if !seen_externs.insert(ext.alias.as_str()) {
                continue;
            }
            let resolved = resolve_extern_specifier(
                &ext.specifier,
                ext.span,
                options.output_dir.as_deref(),
                options.loader_source_map,
            );
            let escaped = escape_single_quoted(&resolved);
            writer.mark(ext.span);
            writer.push_str(&format!(
                "import * as _ext_{} from '{escaped}';\n",
                ext.alias
            ));
            emitted_imports = true;
        }
    }
    if emitted_imports {
        writer.push_str("\n");
    }

    if let Some(b64) = wasm_b64 {
        let escaped_b64 = escape_double_quoted(b64);
        writer.push_str(&format!(
            "const _wasmBytes = Uint8Array.from(atob(\"{escaped_b64}\"), (c) => c.charCodeAt(0));\n"
        ));
        if options.wasm_needs_oob_import {
            writer.push_str(
                "const _wasmImports = { env: { oob() { throw new RangeError(\"List index out of bounds\"); } } };\n",
            );
            writer.push_str(
                "const _wasmExports = (await WebAssembly.instantiate(_wasmBytes, _wasmImports)).instance.exports;\n\n",
            );
        } else {
            writer.push_str(
                "const _wasmExports = (await WebAssembly.instantiate(_wasmBytes)).instance.exports;\n\n",
            );
        }
        if let Some(preamble) = options
            .wasm_bridge_preamble
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            for line in preamble.lines() {
                writer.push_str(line);
                writer.push_str("\n");
            }
            writer.push_str("\n");
        }
    }

    if !runtime_helpers.is_empty() {
        writer.push_str(&runtime_helpers);
        writer.push_str("\n");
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
        writer.mark(info.span);
        if fields_js.is_empty() {
            writer.push_str(&format!(
                "function _default_{name}() {{\n  return {{}};\n}}\n\n"
            ));
        } else {
            writer.push_str(&format!(
                "function _default_{name}() {{\n  return {{ {fields_js} }};\n}}\n\n"
            ));
        }
    }

    // Estado global reativo (vars) + getters lazy (let)
    let let_targets: HashSet<String> = ctx.let_deps.keys().cloned().collect();
    writer.push_str("const state = {\n");
    let mut vars: Vec<(&String, &crate::semantic::symbols::VarInfo)> =
        ctx.symbols.vars.iter().collect();
    vars.sort_by_key(|(name, _)| *name);
    for (name, info) in vars {
        if let_targets.contains(name) {
            continue; // será emitido como getter se houver fórmula let
        }
        let default_val = default_value_js(&info.var_type);
        writer.push_str("  ");
        writer.mark(info.span);
        writer.push_str(&format!("{name}: {default_val},\n"));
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
            | TopLevelItem::ExternBlock(_)
            | TopLevelItem::Import { .. } => {}
        }
    }
    let empty_locals = HashSet::new();
    for (target_name, expr, span) in formulas {
        writer.push_str("  ");
        writer.mark(span);
        writer.push_str(&format!(
            "get {target_name}() {{ return {}; }},\n",
            emit_expr(expr, &empty_locals, &struct_names, ctx, false)
        ));
    }
    writer.push_str("};\n\n");

    // Mapa de blocos ativos (nome -> AbortController) para load idempotente e kill com cancelamento real
    writer.push_str("const _active = new Map();\n\n");

    let mut loop_counter = 0usize;

    // Declaração das funções puras síncronas (`fn`)
    for item in &program.items {
        if let TopLevelItem::FnDef(f) = item {
            if let Some(wrapper) = active_wasm_wrappers.and_then(|ww| ww.get(&f.name)) {
                writer.mark(f.span);
                for line in wrapper.lines() {
                    writer.push_str(line);
                    writer.push_str("\n");
                }
                writer.push_str("\n");
                continue;
            }
            if let Some(&returns_bool) = active_wasm_fns.and_then(|wf| wf.get(&f.name)) {
                writer.mark(f.span);
                if returns_bool {
                    writer.push_str(&format!(
                        "const _fn_{} = (..._a) => Boolean(_wasmExports.{}(..._a));\n\n",
                        f.name, f.name
                    ));
                } else {
                    writer.push_str(&format!(
                        "const _fn_{} = _wasmExports.{};\n\n",
                        f.name, f.name
                    ));
                }
                continue;
            }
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
            writer.mark(f.span);
            writer.push_str(&format!("function _fn_{}({params_js}) {{\n", f.name));
            for stmt in &f.body {
                emit_stmt(
                    &mut writer,
                    stmt,
                    "",
                    false,
                    1,
                    &mut loop_counter,
                    &mut locals,
                    &struct_names,
                    ctx,
                );
            }
            writer.push_str("}\n\n");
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
            writer.mark(block.span);
            writer.push_str(&format!(
                "async function _block_{}({params_js}) {{\n",
                block.name
            ));
            writer.push_str(&format!("  if (_active.has(\"{}\")) return;\n", block.name));
            writer.push_str("  const _ctrl = new AbortController();\n");
            writer.push_str(&format!("  _active.set(\"{}\", _ctrl);\n", block.name));
            writer.push_str("  try {\n");
            for stmt in &block.body {
                emit_stmt(
                    &mut writer,
                    stmt,
                    &block.name,
                    true,
                    2,
                    &mut loop_counter,
                    &mut locals,
                    &struct_names,
                    ctx,
                );
            }
            writer.push_str("  } finally {\n");
            writer.push_str(&format!(
                "    if (_active.get(\"{}\") === _ctrl) _active.delete(\"{}\");\n",
                block.name, block.name
            ));
            writer.push_str("  }\n");
            writer.push_str("}\n\n");
        }
    }

    // Execução de instruções de topo (ex.: load:main())
    let needs_entry = usage.has_entry_stmts
        || (target == crate::Target::Node && usage.uses_console_read);
    if needs_entry {
        writer.push_str("async function _entry() {\n");
        let mut entry_locals = HashSet::new();
        for item in &program.items {
            if let TopLevelItem::Stmt(stmt) = item {
                emit_stmt(
                    &mut writer,
                    stmt,
                    "",
                    false,
                    1,
                    &mut loop_counter,
                    &mut entry_locals,
                    &struct_names,
                    ctx,
                );
            }
        }
        if target == crate::Target::Node && usage.uses_console_read {
            writer.push_str("  _console.close();\n");
        }
        writer.push_str("}\n\n");
        writer.push_str("await _entry();\n");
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
            writer.push_str("\n");
        }

        if block_names.is_empty() {
            writer.push_str("export const load = {};\n\n");
            writer.push_str("export const kill = {};\n\n");
        } else {
            writer.push_str("export const load = {\n");
            for name in &block_names {
                writer.push_str(&format!("  {name}: (...args) => _block_{name}(...args),\n"));
            }
            writer.push_str("};\n\n");

            writer.push_str("export const kill = {\n");
            for name in &block_names {
                writer.push_str(&format!(
                    "  {name}: () => {{ _active.get(\"{name}\")?.abort(); _active.delete(\"{name}\"); }},\n"
                ));
            }
            writer.push_str("};\n\n");
        }

        if fn_names.is_empty() {
            writer.push_str("export { state };\n");
        } else {
            let mut exports = vec!["state".to_string()];
            for name in &fn_names {
                exports.push(format!("_fn_{name} as {name}"));
            }
            writer.push_str(&format!("export {{ {} }};\n", exports.join(", ")));
        }
    }

    let source_map = if options.source_map {
        writer.push_str(&format!("\n//# sourceMappingURL={generated_file}.map\n"));
        writer.builder.as_ref().map(SourceMapBuilder::to_json)
    } else {
        None
    };

    GeneratedJs {
        code: writer.buf,
        source_map,
    }
}

struct CodeWriter<'a> {
    buf: String,
    line: usize,
    col: usize,
    builder: Option<SourceMapBuilder>,
    loader_source_map: Option<&'a crate::loader::SourceMap>,
    output_dir: Option<&'a Path>,
    source_indices: HashMap<String, usize>,
    line_starts: HashMap<usize, Vec<usize>>,
}

impl<'a> CodeWriter<'a> {
    fn new(
        builder: Option<SourceMapBuilder>,
        loader_source_map: Option<&'a crate::loader::SourceMap>,
        output_dir: Option<&'a Path>,
    ) -> Self {
        Self {
            buf: String::new(),
            line: 0,
            col: 0,
            builder,
            loader_source_map,
            output_dir,
            source_indices: HashMap::new(),
            line_starts: HashMap::new(),
        }
    }

    fn push_str(&mut self, s: &str) {
        if self.builder.is_some() {
            for ch in s.chars() {
                if ch == '\n' {
                    self.line += 1;
                    self.col = 0;
                } else {
                    self.col += ch.len_utf16();
                }
            }
        }
        self.buf.push_str(s);
    }

    fn mark(&mut self, span: Span) {
        let (Some(builder), Some(lsm)) = (self.builder.as_mut(), self.loader_source_map) else {
            return;
        };
        let Some((entry, local_span)) = lsm.locate_span(span) else {
            return;
        };

        let source_idx = if let Some(&idx) = self.source_indices.get(&entry.path) {
            idx
        } else {
            let display_name = match self.output_dir {
                Some(out_dir) => relative_path_posix(out_dir, Path::new(&entry.path)),
                None => path_to_posix(Path::new(&entry.path)),
            };
            let idx = builder.add_source(display_name, entry.source.clone());
            self.source_indices.insert(entry.path.clone(), idx);
            self.line_starts
                .insert(idx, compute_line_starts(&entry.source));
            idx
        };

        let starts = self.line_starts.get(&source_idx).expect("cached line starts");
        let (orig_line, orig_col) = offset_to_line_col_0based(&entry.source, starts, local_span.start);
        builder.add_mapping(self.line, self.col, source_idx, orig_line, orig_col);
    }
}

fn compute_line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn offset_to_line_col_0based(source: &str, line_starts: &[usize], byte_offset: usize) -> (usize, usize) {
    let mut offset = byte_offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let line_idx = match line_starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let line_start = line_starts[line_idx];
    let col_utf16: usize = source[line_start..offset].chars().map(char::len_utf16).sum();
    (line_idx, col_utf16)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let abs = if path.is_relative() {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    } else {
        path.to_path_buf()
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(c) => out.push(c),
        }
    }
    out
}

fn path_to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[allow(dead_code)]
fn resolve_for_rel(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let norm = normalize_lexical(path);
    if let Some(parent) = norm.parent() {
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            if let Some(name) = norm.file_name() {
                return canon_parent.join(name);
            }
        }
    }
    norm
}

fn relative_path_posix(from_dir: &Path, to_path: &Path) -> String {
    let from = resolve_for_rel(from_dir);
    let to = resolve_for_rel(to_path);

    let from_comps: Vec<Component<'_>> = from.components().collect();
    let to_comps: Vec<Component<'_>> = to.components().collect();

    let mut common = 0usize;
    while common < from_comps.len()
        && common < to_comps.len()
        && from_comps[common] == to_comps[common]
    {
        common += 1;
    }

    if common == 0 {
        return path_to_posix(&to);
    }

    let mut parts: Vec<String> = Vec::new();
    for comp in &from_comps[common..] {
        if matches!(comp, Component::Normal(_)) {
            parts.push("..".to_string());
        }
    }
    for comp in &to_comps[common..] {
        if let Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().into_owned());
        }
    }

    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn resolve_extern_specifier(
    specifier: &str,
    span: Span,
    output_dir: Option<&Path>,
    loader_source_map: Option<&crate::loader::SourceMap>,
) -> String {
    if !specifier.starts_with("./") && !specifier.starts_with("../") {
        return specifier.to_string();
    }
    let (Some(out_dir), Some(lsm)) = (output_dir, loader_source_map) else {
        return specifier.to_string();
    };
    let Some((entry, _)) = lsm.locate_span(span) else {
        return specifier.to_string();
    };
    let decl_dir = Path::new(&entry.path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let target = decl_dir.join(specifier);
    let rel = relative_path_posix(out_dir, &target);
    if rel.starts_with("./") || rel.starts_with("../") || Path::new(&rel).is_absolute() {
        rel
    } else {
        format!("./{rel}")
    }
}

fn escape_single_quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

#[derive(Debug, Default)]
struct RuntimeUsage {
    uses_console_print: bool,
    uses_console_read: bool,
    uses_console_read_key: bool,
    uses_list: bool,
    uses_map: bool,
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
    fn scan(
        program: &Program,
        wasm_functions: Option<&HashMap<String, bool>>,
        wasm_fn_wrappers: Option<&HashMap<String, String>>,
    ) -> Self {
        let mut usage = Self::default();
        for item in &program.items {
            match item {
                TopLevelItem::Import { .. } | TopLevelItem::ExternBlock(_) => {}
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
                    let is_wasm_fn = wasm_functions.is_some_and(|wf| wf.contains_key(&f.name))
                        || wasm_fn_wrappers.is_some_and(|ww| ww.contains_key(&f.name));
                    if is_wasm_fn {
                        continue;
                    }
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

fn emit_runtime(usage: &RuntimeUsage, target: crate::Target) -> (String, String) {
    let mut node_imports_out = String::new();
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
            node_imports_out = imports.join("\n");
            node_imports_out.push('\n');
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

    let helpers_out = if parts.is_empty() {
        String::new()
    } else {
        let mut out = parts.join("\n\n");
        out.push('\n');
        out
    };
    (node_imports_out, helpers_out)
}

fn collect_formulas<'a>(stmts: &'a [Stmt], out: &mut Vec<(&'a str, &'a Expr, Span)>) {
    for stmt in stmts {
        collect_formula_stmt(stmt, out);
    }
}

fn collect_formula_stmt<'a>(stmt: &'a Stmt, out: &mut Vec<(&'a str, &'a Expr, Span)>) {
    match stmt {
        Stmt::LetFormula { expr, target, span } => out.push((target.as_str(), expr, *span)),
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

fn is_sync_call(module: &str, action: &str, ctx: &SemanticContext) -> bool {
    if let Some(ext) = ctx.symbols.externs.get(module) {
        return ext
            .functions
            .get(action)
            .map(|f| !f.is_async)
            .unwrap_or(true);
    }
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

fn condition_contains_call(cond: &Condition, ctx: &SemanticContext) -> bool {
    match cond {
        Condition::Expr(e) => expr_contains_call(e, ctx),
        Condition::Distributed { value, .. } => expr_contains_call(value, ctx),
    }
}

fn expr_contains_call(expr: &Expr, ctx: &SemanticContext) -> bool {
    match &expr.kind {
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            if is_sync_call(module, action, ctx) {
                args.iter().any(|arg| match arg {
                    CallArg::Expr(e) => expr_contains_call(e, ctx),
                    CallArg::Interpolated(parts) => parts.iter().any(|p| expr_contains_call(p, ctx)),
                })
            } else {
                true
            }
        }
        ExprKind::Unary { expr: inner, .. } => expr_contains_call(inner, ctx),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_call(left, ctx) || expr_contains_call(right, ctx)
        }
        ExprKind::FnCall { args, .. } => args.iter().any(|a| expr_contains_call(a, ctx)),
        ExprKind::ListLit(elems) => elems.iter().any(|e| expr_contains_call(e, ctx)),
        ExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_contains_call(k, ctx) || expr_contains_call(v, ctx)),
        ExprKind::Index { target, index } => {
            expr_contains_call(target, ctx) || expr_contains_call(index, ctx)
        }
        ExprKind::StructLit { fields, .. } => fields.iter().any(|(_, e)| expr_contains_call(e, ctx)),
        ExprKind::FieldAccess { target, .. } => expr_contains_call(target, ctx),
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
    if let Some(ext) = ctx.symbols.externs.get(module) {
        let joined = emitted.join(", ");
        return format!("_ext_{}.{action}({joined})", ext.alias);
    }
    if module == "math"
        && matches!(
            action,
            "sqrt" | "abs" | "floor" | "ceil" | "round" | "min" | "max" | "pow"
        )
    {
        let joined = emitted.join(", ");
        return format!("Math.{action}({joined})");
    }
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
    writer: &mut CodeWriter<'_>,
    stmt: &Stmt,
    current_block: &str,
    in_block: bool,
    indent: usize,
    loop_counter: &mut usize,
    locals: &mut HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
) {
    let pad = "  ".repeat(indent);
    match stmt {
        Stmt::LocalVars { decls, .. } => {
            for decl in decls {
                let default_val = default_value_js(&decl.var_type);
                for name in &decl.names {
                    locals.insert(name.clone());
                    writer.push_str(&pad);
                    writer.mark(decl.span);
                    writer.push_str(&format!("let _local_{name} = {default_val};\n"));
                }
            }
        }
        Stmt::Attribute {
            target,
            value,
            span,
        } => {
            let target_ref = var_ref(target, locals);
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str(&format!("{target_ref} = {val_js};\n"));
            if in_block && expr_contains_call(value, ctx) {
                writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
        }
        Stmt::AttributeIndex {
            target,
            index,
            value,
            span,
        } => {
            let target_ref = var_ref(target, locals);
            let idx_js = emit_expr(index, locals, struct_names, ctx, in_block);
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str(&format!("_list.set({target_ref}, {idx_js}, {val_js});\n"));
            if in_block && (expr_contains_call(index, ctx) || expr_contains_call(value, ctx)) {
                writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
        }
        Stmt::AttributePath {
            target,
            steps,
            value,
            span,
        } => {
            let Some((last, prefix)) = steps.split_last() else {
                return;
            };
            let mut base = var_ref(target, locals);
            let mut has_async = expr_contains_call(value, ctx);
            for step in prefix {
                match step {
                    AccessStep::Field(f) => {
                        base = format!("{base}.{f}");
                    }
                    AccessStep::Index(idx) => {
                        if expr_contains_call(idx, ctx) {
                            has_async = true;
                        }
                        let idx_js = emit_expr(idx, locals, struct_names, ctx, in_block);
                        base = format!("_list.get({base}, {idx_js})");
                    }
                }
            }
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            match last {
                AccessStep::Field(f) => writer.push_str(&format!("{base}.{f} = {val_js};\n")),
                AccessStep::Index(idx) => {
                    if expr_contains_call(idx, ctx) {
                        has_async = true;
                    }
                    let idx_js = emit_expr(idx, locals, struct_names, ctx, in_block);
                    writer.push_str(&format!("_list.set({base}, {idx_js}, {val_js});\n"));
                }
            }
            if in_block && has_async {
                writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
        }
        Stmt::LetFormula { .. } => {
            // Já emitido como getter reativo em `state`
        }
        Stmt::Load { target, args, span } => {
            let emitted_args = args
                .iter()
                .map(|a| emit_expr(a, locals, struct_names, ctx, in_block))
                .collect::<Vec<_>>()
                .join(", ");
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str(&format!("await _block_{target}({emitted_args});\n"));
            if in_block {
                writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
        }
        Stmt::Kill { target, span } => {
            writer.push_str(&pad);
            writer.mark(*span);
            if in_block && target == current_block {
                writer.push_str(&format!(
                    "_active.get(\"{target}\")?.abort(); _active.delete(\"{target}\"); return;\n"
                ));
            } else {
                writer.push_str(&format!(
                    "_active.get(\"{target}\")?.abort(); _active.delete(\"{target}\");\n"
                ));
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
            writer.push_str(&pad);
            writer.mark(*span);
            if is_sync_call(module, action, ctx) {
                writer.push_str(&format!("{call_js};\n"));
                let has_async_arg = args.iter().any(|arg| match arg {
                    CallArg::Expr(e) => expr_contains_call(e, ctx),
                    CallArg::Interpolated(parts) => parts.iter().any(|p| expr_contains_call(p, ctx)),
                });
                if in_block && has_async_arg {
                    writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
                }
            } else {
                writer.push_str(&format!("await {call_js};\n"));
                if in_block {
                    writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
                }
            }
        }
        Stmt::Pipe { steps, .. } => {
            for step in steps {
                emit_stmt(
                    writer,
                    step,
                    current_block,
                    in_block,
                    indent,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                );
            }
        }
        Stmt::If {
            condition,
            then_body,
            else_body,
            span,
        } => {
            let cond_js = emit_condition(condition, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            if in_block && condition_contains_call(condition, ctx) {
                let id = *loop_counter;
                *loop_counter += 1;
                writer.push_str(&format!(
                    "const _cond_{id} = {cond_js};\n{pad}if (_ctrl.signal.aborted) return;\n{pad}if (_cond_{id}) {{\n"
                ));
            } else {
                writer.push_str(&format!("if ({cond_js}) {{\n"));
            }
            for s in then_body {
                emit_stmt(
                    writer,
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                );
            }
            if let Some(else_stmts) = else_body {
                writer.push_str(&format!("{pad}}} else {{\n"));
                for s in else_stmts {
                    emit_stmt(
                        writer,
                        s,
                        current_block,
                        in_block,
                        indent + 1,
                        loop_counter,
                        locals,
                        struct_names,
                        ctx,
                    );
                }
            }
            writer.push_str(&format!("{pad}}}\n"));
        }
        Stmt::While {
            condition,
            body,
            span,
        } => {
            let cond_js = emit_condition(condition, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str(&format!("while ({cond_js}) {{\n"));
            if in_block {
                let inner_pad = "  ".repeat(indent + 1);
                writer.push_str(&format!("{inner_pad}if (_ctrl.signal.aborted) return;\n"));
            }
            for s in body {
                emit_stmt(
                    writer,
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                );
            }
            writer.push_str(&format!("{pad}}}\n"));
            if in_block && condition_contains_call(condition, ctx) {
                writer.push_str(&format!("{pad}if (_ctrl.signal.aborted) return;\n"));
            }
        }
        Stmt::For {
            var,
            source,
            body,
            span,
        } => match source {
            ForSource::Range { start, end } => {
                let start_js = emit_expr(start, locals, struct_names, ctx, in_block);
                let end_js = emit_expr(end, locals, struct_names, ctx, in_block);
                let id = *loop_counter;
                *loop_counter += 1;
                let inner_pad = "  ".repeat(indent + 1);
                let body_pad = "  ".repeat(indent + 2);
                writer.push_str(&pad);
                writer.mark(*span);
                writer.push_str("{\n");
                writer.push_str(&format!("{inner_pad}const _end_{id} = {end_js};\n"));
                writer.push_str(&format!(
                    "{inner_pad}for (let _local_{var} = {start_js}; _local_{var} < _end_{id}; _local_{var}++) {{\n"
                ));
                if in_block {
                    writer.push_str(&format!("{body_pad}if (_ctrl.signal.aborted) return;\n"));
                }
                let inserted = locals.insert(var.clone());
                for s in body {
                    emit_stmt(
                        writer,
                        s,
                        current_block,
                        in_block,
                        indent + 2,
                        loop_counter,
                        locals,
                        struct_names,
                        ctx,
                    );
                }
                if inserted {
                    locals.remove(var);
                }
                writer.push_str(&format!("{inner_pad}}}\n"));
                writer.push_str(&format!("{pad}}}\n"));
            }
            ForSource::Iterable(expr) => {
                let expr_js = emit_expr(expr, locals, struct_names, ctx, in_block);
                let body_pad = "  ".repeat(indent + 1);
                writer.push_str(&pad);
                writer.mark(*span);
                writer.push_str(&format!("for (const _local_{var} of {expr_js}) {{\n"));
                if in_block {
                    writer.push_str(&format!("{body_pad}if (_ctrl.signal.aborted) return;\n"));
                }
                let inserted = locals.insert(var.clone());
                for s in body {
                    emit_stmt(
                        writer,
                        s,
                        current_block,
                        in_block,
                        indent + 1,
                        loop_counter,
                        locals,
                        struct_names,
                        ctx,
                    );
                }
                if inserted {
                    locals.remove(var);
                }
                writer.push_str(&format!("{pad}}}\n"));
            }
        },
        Stmt::Break { span } => {
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str("break;\n");
        }
        Stmt::Continue { span } => {
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str("continue;\n");
        }
        Stmt::Return { value, span } => {
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str(&format!("return {val_js};\n"));
        }
        Stmt::Throw { value, span } => {
            let val_js = emit_expr(value, locals, struct_names, ctx, in_block);
            writer.push_str(&pad);
            writer.mark(*span);
            if in_block && expr_contains_call(value, ctx) {
                let id = *loop_counter;
                *loop_counter += 1;
                writer.push_str(&format!(
                    "const _throw_{id} = {val_js};\n{pad}if (_ctrl.signal.aborted) return;\n{pad}throw new Error(_throw_{id});\n"
                ));
            } else {
                writer.push_str(&format!("throw new Error({val_js});\n"));
            }
        }
        Stmt::TryCatch {
            try_body,
            err_var,
            catch_body,
            span,
        } => {
            let id = *loop_counter;
            *loop_counter += 1;
            let inner_pad = "  ".repeat(indent + 1);
            writer.push_str(&pad);
            writer.mark(*span);
            writer.push_str("try {\n");
            for s in try_body {
                emit_stmt(
                    writer,
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                );
            }
            writer.push_str(&format!("{pad}}} catch (_raw_err_{id}) {{\n"));
            if in_block {
                writer.push_str(&format!("{inner_pad}if (_ctrl.signal.aborted) return;\n"));
            }
            writer.push_str(&format!(
                "{inner_pad}const _local_{err_var} = (_raw_err_{id} instanceof Error ? _raw_err_{id}.message : String(_raw_err_{id}));\n"
            ));
            let inserted = locals.insert(err_var.clone());
            for s in catch_body {
                emit_stmt(
                    writer,
                    s,
                    current_block,
                    in_block,
                    indent + 1,
                    loop_counter,
                    locals,
                    struct_names,
                    ctx,
                );
            }
            if inserted {
                locals.remove(err_var);
            }
            writer.push_str(&format!("{pad}}}\n"));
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

fn eval_const_num(expr: &Expr) -> Option<f64> {
    match &expr.kind {
        ExprKind::Number(n) => n.is_finite().then_some(*n),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => {
            let val = -eval_const_num(inner)?;
            val.is_finite().then_some(val)
        }
        ExprKind::Binary { left, op, right } => {
            let l = eval_const_num(left)?;
            let r = eval_const_num(right)?;
            let val = match op {
                BinOp::Add => l + r,
                BinOp::Sub => l - r,
                BinOp::Mul => l * r,
                BinOp::Div => l / r,
                BinOp::Mod => l % r,
                _ => return None,
            };
            val.is_finite().then_some(val)
        }
        _ => None,
    }
}

fn format_folded_num(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "(-0)".to_string()
    } else if n < 0.0 {
        format!("({n})")
    } else {
        n.to_string()
    }
}

fn emit_expr(
    expr: &Expr,
    locals: &HashSet<String>,
    struct_names: &HashSet<String>,
    ctx: &SemanticContext,
    in_block: bool,
) -> String {
    if matches!(
        &expr.kind,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            ..
        } | ExprKind::Binary { .. }
    ) {
        if let Some(val) = eval_const_num(expr) {
            return format_folded_num(val);
        }
    }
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
            if is_sync_call(module, action, ctx) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::loader::SourceMap;
    use crate::parser::parser::Parser;
    use crate::semantic;

    fn compile_src(src: &str) -> (Program, SemanticContext, SourceMap) {
        let mut sm = SourceMap::new();
        let base = sm.add_file("/proj/main.txr".to_string(), src.to_string());
        let tokens = Lexer::new_with_offset(src, base).tokenize().unwrap();
        let program = Parser::new(tokens).parse_program().unwrap();
        let ctx = semantic::analyze_for_target(&program, crate::Target::Node).unwrap();
        (program, ctx, sm)
    }

    #[test]
    fn generates_without_sourcemap_comment_by_default() {
        let src = "main(\n  console:printLine('hi')\n)\nload:main()\n";
        let (program, ctx, _) = compile_src(src);
        let js = generate(&program, &ctx);
        assert!(!js.contains("sourceMappingURL"));
        let js_web = generate_for_target(&program, &ctx, crate::Target::Web);
        assert!(!js_web.contains("sourceMappingURL"));
    }

    #[test]
    fn generates_sourcemap_v3_with_comment_and_mappings() {
        let src = "fn add(num: a, num: b) -> num (\n  return a + b\n)\nmain(\n  console:printLine('sum=' (add(2, 3)))\n)\nload:main()\n";
        let (program, ctx, sm) = compile_src(src);
        let opts = CodegenOptions {
            source_map: true,
            generated_file: Some("app.mjs".to_string()),
            output_dir: Some(PathBuf::from("/proj/dist")),
            loader_source_map: Some(&sm),
            ..Default::default()
        };
        let generated = generate_with_options(&program, &ctx, crate::Target::Node, &opts);
        assert!(generated.code.ends_with("\n//# sourceMappingURL=app.mjs.map\n"));
        let map = generated.source_map.expect("source map JSON expected");
        assert!(map.contains("\"version\":3"));
        assert!(map.contains("\"file\":\"app.mjs\""));
        assert!(map.contains("\"sources\":[\"../main.txr\"]"));
        assert!(map.contains("\"sourcesContent\":[\"fn add"));
        assert!(!map.contains("\"mappings\":\"\""));
    }

    #[test]
    fn emits_extern_imports_after_node_imports_and_rewrites_relative_paths() {
        let src = r#"extern './helper.mjs' as helper (
  fn clamp(num: val, num: lo, num: hi) -> num
  async fn fetchLabel(text: id) -> text
  async fn notify(text: msg)
)
extern 'node:crypto' as crypto (
  fn randomUUID() -> text
)
extern 'dayjs' as dayjs (
  fn format(text: s) -> text
)
main(
  vars(
    num: n
    text: label, id, formatted
  )
  attribute:n = helper:clamp(150, 0, 100)
  attribute:label = helper:fetchLabel('abc')
  attribute:id = crypto:randomUUID()
  attribute:formatted = dayjs:format('2026-01-01')
  helper:notify(label)
  if helper:fetchLabel('x') == 'ok' then
    console:printLine('ok')
  end
  console:printLine(file:exists('/tmp/a'))
)
load:main()
"#;
        let (program, ctx, sm) = compile_src(src);
        let opts = CodegenOptions {
            source_map: false,
            generated_file: Some("app.mjs".to_string()),
            output_dir: Some(PathBuf::from("/proj/dist")),
            loader_source_map: Some(&sm),
            ..Default::default()
        };
        let generated = generate_with_options(&program, &ctx, crate::Target::Node, &opts);
        let code = &generated.code;

        let node_fs_pos = code.find("from \"node:fs/promises\";").unwrap();
        let helper_pos = code
            .find("import * as _ext_helper from '../helper.mjs';")
            .unwrap();
        let crypto_pos = code
            .find("import * as _ext_crypto from 'node:crypto';")
            .unwrap();
        let dayjs_pos = code
            .find("import * as _ext_dayjs from 'dayjs';")
            .unwrap();
        assert!(node_fs_pos < helper_pos);
        assert!(helper_pos < crypto_pos);
        assert!(crypto_pos < dayjs_pos);

        // Sync extern call has no await and no immediate abort check
        assert!(code.contains("_local_n = _ext_helper.clamp(150, 0, 100);\n    _local_label = (await _ext_helper.fetchLabel(\"abc\"));\n    if (_ctrl.signal.aborted) return;"));
        // Async void extern statement awaits and checks abort
        assert!(code.contains("await _ext_helper.notify(_local_label);\n    if (_ctrl.signal.aborted) return;"));
        // Async extern in `if` condition extracts `_cond_` and checks abort
        assert!(code.contains("const _cond_"));
        assert!(code.contains("(await _ext_helper.fetchLabel(\"x\")) === \"ok\""));
        // Sync extern calls emit `_ext_<alias>.<action>`
        assert!(code.contains("_ext_crypto.randomUUID()"));
        assert!(code.contains("_ext_dayjs.format(\"2026-01-01\")"));
    }

    #[test]
    fn emits_literal_relative_extern_when_output_dir_absent() {
        let src = r#"extern './helper.mjs' as helper (
  fn add(num: a, num: b) -> num
)
main(
  vars(num: r)
  attribute:r = helper:add(1, 2)
)
load:main()
"#;
        let (program, ctx, _) = compile_src(src);
        let js = generate(&program, &ctx);
        assert!(js.contains("import * as _ext_helper from './helper.mjs';"));
    }

    #[test]
    fn rewrites_relative_extern_from_imported_subdir_file() {
        let mut sm = SourceMap::new();
        let lib_src = "extern './utils.mjs' as utils (\n  fn twice(num: x) -> num\n)\n";
        let main_src = "main(\n  vars(num: x)\n  attribute:x = utils:twice(3)\n)\nload:main()\n";
        let base_lib = sm.add_file("/proj/src/lib/lib.txr".to_string(), lib_src.to_string());
        let base_main = sm.add_file("/proj/src/main.txr".to_string(), main_src.to_string());
        let mut items = Parser::new(Lexer::new_with_offset(lib_src, base_lib).tokenize().unwrap())
            .parse_program()
            .unwrap()
            .items;
        items.extend(
            Parser::new(Lexer::new_with_offset(main_src, base_main).tokenize().unwrap())
                .parse_program()
                .unwrap()
                .items,
        );
        let program = Program { items };
        let ctx = semantic::analyze_for_target(&program, crate::Target::Node).unwrap();
        let opts = CodegenOptions {
            source_map: true,
            generated_file: Some("main.mjs".to_string()),
            output_dir: Some(PathBuf::from("/proj/dist")),
            loader_source_map: Some(&sm),
            ..Default::default()
        };
        let generated = generate_with_options(&program, &ctx, crate::Target::Node, &opts);
        assert!(generated
            .code
            .contains("import * as _ext_utils from '../src/lib/utils.mjs';"));
        let map = generated.source_map.unwrap();
        assert!(map.contains("\"../src/lib/lib.txr\""));
        assert!(map.contains("\"../src/main.txr\""));
    }

    #[test]
    fn emits_direct_math_calls_without_runtime_wrapper() {
        let src = r#"
vars(
  num: x, y, r1, r2, r3, r4, r5, r6, r7, r8
)
main(
  attribute:x = 9
  attribute:y = 2
  attribute:r1 = math:sqrt(x)
  attribute:r2 = math:abs(x)
  attribute:r3 = math:floor(x)
  attribute:r4 = math:ceil(x)
  attribute:r5 = math:round(x)
  attribute:r6 = math:min(x, y)
  attribute:r7 = math:max(x, y)
  attribute:r8 = math:pow(x, y)
)
load:main()
"#;
        let (program, ctx, _) = compile_src(src);
        let js = generate(&program, &ctx);
        assert!(!js.contains("_math"), "não deve conter `_math`:\n{js}");
        assert!(js.contains("Math.sqrt(state.x)"));
        assert!(js.contains("Math.abs(state.x)"));
        assert!(js.contains("Math.floor(state.x)"));
        assert!(js.contains("Math.ceil(state.x)"));
        assert!(js.contains("Math.round(state.x)"));
        assert!(js.contains("Math.min(state.x, state.y)"));
        assert!(js.contains("Math.max(state.x, state.y)"));
        assert!(js.contains("Math.pow(state.x, state.y)"));
    }

    #[test]
    fn constant_folds_safe_finite_numeric_expressions_and_preserves_edge_cases() {
        let src = r#"
vars(
  num: a, b, c, d, e, f, g, h
)
main(
  attribute:a = 2 + 3
  attribute:b = (2 + 3) * 4
  attribute:c = -2 * 3
  attribute:d = 0 * -1
  attribute:e = 1 / 0
  attribute:f = -1 / 0
  attribute:g = 0 / 0
  attribute:h = 10 % 0
)
load:main()
"#;
        let (program, ctx, _) = compile_src(src);
        let js = generate(&program, &ctx);
        assert!(js.contains("state.a = 5;"), "esperava `2 + 3` -> `5`:\n{js}");
        assert!(
            js.contains("state.b = 20;"),
            "esperava `(2 + 3) * 4` -> `20`:\n{js}"
        );
        assert!(
            js.contains("state.c = (-6);"),
            "esperava `-2 * 3` -> `(-6)`:\n{js}"
        );
        assert!(
            js.contains("state.d = (-0);"),
            "esperava `0 * -1` -> `(-0)` preservando sinal:\n{js}"
        );
        assert!(
            js.contains("state.e = (1 / 0);"),
            "não deve dobrar `1 / 0`:\n{js}"
        );
        assert!(
            js.contains("state.f = ((-1) / 0);"),
            "não deve dobrar `-1 / 0`:\n{js}"
        );
        assert!(
            js.contains("state.g = (0 / 0);"),
            "não deve dobrar `0 / 0`:\n{js}"
        );
        assert!(
            js.contains("state.h = (10 % 0);"),
            "não deve dobrar `10 % 0`:\n{js}"
        );
        assert!(!js.contains("Infinity"), "não deve emitir `Infinity`:\n{js}");
        assert!(!js.contains("NaN"), "não deve emitir `NaN`:\n{js}");

        // Overflow (1e308 * 10 -> Infinity) via AST direta
        let span = Span { start: 0, end: 0 };
        let overflow_expr = Expr {
            kind: ExprKind::Binary {
                left: Box::new(Expr {
                    kind: ExprKind::Number(1e308),
                    span,
                }),
                op: BinOp::Mul,
                right: Box::new(Expr {
                    kind: ExprKind::Number(10.0),
                    span,
                }),
            },
            span,
        };
        assert!(eval_const_num(&overflow_expr).is_none());
        let overflow_js = emit_expr(
            &overflow_expr,
            &HashSet::new(),
            &HashSet::new(),
            &ctx,
            false,
        );
        assert!(
            overflow_js.contains(" * 10)"),
            "esperava expressão binária preservada: {overflow_js}"
        );
        assert!(!overflow_js.contains("Infinity"));
    }

    fn decode_vlq_first_mapping_per_line(mappings: &str) -> Vec<(usize, usize)> {
        fn b64_val(b: u8) -> Option<i64> {
            match b {
                b'A'..=b'Z' => Some((b - b'A') as i64),
                b'a'..=b'z' => Some((b - b'a' + 26) as i64),
                b'0'..=b'9' => Some((b - b'0' + 52) as i64),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        }
        let mut out = Vec::new();
        let mut orig_line: i64 = 0;
        let mut _gen_col: i64 = 0;
        let mut _src_idx: i64 = 0;
        let mut _orig_col: i64 = 0;
        for (gen_line, line_str) in mappings.split(';').enumerate() {
            _gen_col = 0;
            for (seg_idx, seg) in line_str.split(',').enumerate() {
                if seg.is_empty() {
                    continue;
                }
                let bytes = seg.as_bytes();
                let mut pos = 0usize;
                let mut fields = Vec::new();
                while pos < bytes.len() {
                    let mut result: i64 = 0;
                    let mut shift = 0;
                    loop {
                        let digit = b64_val(bytes[pos]).unwrap();
                        pos += 1;
                        result |= (digit & 31) << shift;
                        shift += 5;
                        if (digit & 32) == 0 {
                            break;
                        }
                    }
                    let signed = if (result & 1) == 1 {
                        -(result >> 1)
                    } else {
                        result >> 1
                    };
                    fields.push(signed);
                }
                _gen_col += fields[0];
                if fields.len() >= 4 {
                    _src_idx += fields[1];
                    orig_line += fields[2];
                    _orig_col += fields[3];
                    if seg_idx == 0 {
                        out.push((gen_line, orig_line as usize));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn wasm_integration_uses_atob_delegates_fns_treeshakes_and_keeps_sourcemap_lines_exact() {
        let src = "\
fn add(num: a, num: b) -> num (
  return a + b
)
fn isPos(num: x) -> bool (
  return x > 0
)
fn onlyText(text: s) -> text (
  return text:upper(s)
)
main(
  vars(num: r)
  attribute:r = add(2, 3)
)
load:main()
";
        let (program, ctx, sm) = compile_src(src);
        let mut wasm_fns = HashMap::new();
        wasm_fns.insert("add".to_string(), false);
        wasm_fns.insert("isPos".to_string(), true);
        wasm_fns.insert("onlyText".to_string(), false);

        let opts = CodegenOptions {
            source_map: true,
            generated_file: Some("app.mjs".to_string()),
            output_dir: Some(PathBuf::from("/proj/dist")),
            loader_source_map: Some(&sm),
            wasm_bytes_base64: Some("AGFzbQEAAAA=".to_string()),
            wasm_functions: Some(wasm_fns),
            ..Default::default()
        };
        let generated = generate_with_options(&program, &ctx, crate::Target::Web, &opts);
        let code = &generated.code;

        assert!(code.contains(
            "const _wasmBytes = Uint8Array.from(atob(\"AGFzbQEAAAA=\"), (c) => c.charCodeAt(0));"
        ));
        assert!(code.contains(
            "const _wasmExports = (await WebAssembly.instantiate(_wasmBytes)).instance.exports;"
        ));
        assert!(!code.contains("Buffer.from"));
        assert!(!code.contains("node:"));

        assert!(code.contains("const _fn_add = _wasmExports.add;"));
        assert!(code.contains("const _fn_isPos = (..._a) => Boolean(_wasmExports.isPos(..._a));"));
        assert!(!code.contains("function _fn_add("));
        assert!(!code.contains("function _fn_isPos("));
        assert!(!code.contains("const _text = {"));
        assert!(code.contains("export { state, _fn_add as add, _fn_isPos as isPos, _fn_onlyText as onlyText };"));

        // Verifica que os mappings do Source Map v3 apontam para as linhas exatas após inserir o loader Wasm
        let map_json = generated.source_map.expect("source map esperado");
        let mappings_key = "\"mappings\":\"";
        let start = map_json.find(mappings_key).unwrap() + mappings_key.len();
        let end = start + map_json[start..].find('"').unwrap();
        let pairs = decode_vlq_first_mapping_per_line(&map_json[start..end]);

        let gen_line_of = |needle: &str| {
            code.lines()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("linha não encontrada: {needle}"))
        };
        let src_line_of = |needle: &str| {
            src.lines()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("linha fonte não encontrada: {needle}"))
        };

        assert!(pairs.contains(&(gen_line_of("const _fn_add ="), src_line_of("fn add("))));
        assert!(pairs.contains(&(gen_line_of("const _fn_isPos ="), src_line_of("fn isPos("))));
        assert!(pairs.contains(&(gen_line_of("async function _block_main("), src_line_of("main("))));
        assert!(pairs.contains(&(
            gen_line_of("_local_r = _fn_add(2, 3);"),
            src_line_of("attribute:r = add(2, 3)")
        )));
    }

    #[test]
    fn wasm_oob_import_bridge_preamble_and_wrappers_emit_cleanly_with_exact_sourcemap() {
        let src = "\
fn sumList(list<num>: xs) -> num (
  vars(num: acc)
  attribute:acc = 0
  for (x in xs) (
    attribute:acc = acc + x
  )
  return acc
)
fn scale(num: x) -> num (
  return x * 2
)
fn wrappedOnly(num: x) -> num (
  vars(list<num>: tmp)
  attribute:tmp = [x]
  attribute:tmp[0] = x + 1
  return tmp[0]
)
main(
  vars(num: r)
  attribute:r = scale(3) + wrappedOnly(4)
)
load:main()
";
        let (program, ctx, sm) = compile_src(src);

        let preamble = "\
let _wasmDepth = 0;
function _wasmWriteList(arr) {
  return _wasmExports.__trix_list_new(arr.length);
}
function _wasmReadList(ptr) {
  return [];
}"
        .to_string();

        let sum_wrapper = "\
const _fn_sumList = (xs) => {
  _wasmDepth++;
  try {
    const _p0 = _wasmWriteList(xs);
    return _wasmExports.sumList(_p0);
  } finally {
    if (--_wasmDepth === 0) _wasmExports.__trix_reset_heap();
  }
};"
        .to_string();

        let wrapped_only_wrapper = "\
const _fn_wrappedOnly = (x) => {
  _wasmDepth++;
  try {
    return _wasmExports.wrappedOnly(x);
  } finally {
    if (--_wasmDepth === 0) _wasmExports.__trix_reset_heap();
  }
};"
        .to_string();

        let mut wasm_fns = HashMap::new();
        wasm_fns.insert("scale".to_string(), false);
        // Mesmo presente em wasm_functions, wasm_fn_wrappers deve ter precedência
        wasm_fns.insert("wrappedOnly".to_string(), false);

        let mut wasm_wrappers = HashMap::new();
        wasm_wrappers.insert("sumList".to_string(), sum_wrapper);
        wasm_wrappers.insert("wrappedOnly".to_string(), wrapped_only_wrapper);

        let opts = CodegenOptions {
            source_map: true,
            generated_file: Some("app.mjs".to_string()),
            output_dir: Some(PathBuf::from("/proj/dist")),
            loader_source_map: Some(&sm),
            wasm_bytes_base64: Some("AGFzbQEAAAA=".to_string()),
            wasm_functions: Some(wasm_fns),
            wasm_needs_oob_import: true,
            wasm_bridge_preamble: Some(preamble),
            wasm_fn_wrappers: Some(wasm_wrappers),
        };
        let generated = generate_with_options(&program, &ctx, crate::Target::Web, &opts);
        let code = &generated.code;

        // Import OOB com RangeError e instanciação com _wasmImports
        assert!(code.contains(
            "const _wasmBytes = Uint8Array.from(atob(\"AGFzbQEAAAA=\"), (c) => c.charCodeAt(0));"
        ));
        assert!(code.contains(
            "const _wasmImports = { env: { oob() { throw new RangeError(\"List index out of bounds\"); } } };"
        ));
        assert!(code.contains(
            "const _wasmExports = (await WebAssembly.instantiate(_wasmBytes, _wasmImports)).instance.exports;"
        ));

        // Zero Buffer.from e zero node:* em --target=web
        assert!(!code.contains("Buffer.from"));
        assert!(!code.contains("node:"));

        // Preamble emitido logo após _wasmExports
        let exports_pos = code.find("const _wasmExports =").unwrap();
        let preamble_pos = code.find("let _wasmDepth = 0;").unwrap();
        let read_list_pos = code.find("function _wasmReadList(ptr) {").unwrap();
        let state_pos = code.find("const state = {").unwrap();
        assert!(exports_pos < preamble_pos);
        assert!(preamble_pos < read_list_pos);
        assert!(read_list_pos < state_pos);

        // Wrappers substituem corpos JS; scalar continua direto; export --target=web preservado
        assert!(code.contains("const _fn_sumList = (xs) => {"));
        assert!(!code.contains("function _fn_sumList("));
        assert!(code.contains("const _fn_wrappedOnly = (x) => {"));
        assert!(!code.contains("function _fn_wrappedOnly("));
        assert!(!code.contains("const _fn_wrappedOnly = _wasmExports.wrappedOnly;"));
        assert!(code.contains("const _fn_scale = _wasmExports.scale;"));
        // RuntimeUsage::scan pulou corpo de wrappedOnly (que usava `attribute:tmp[0]`)
        assert!(
            !code.contains("const _list = {"),
            "helper `_list` deveria ser eliminado por tree-shaking:\n{code}"
        );
        assert!(code.contains(
            "export { state, _fn_scale as scale, _fn_sumList as sumList, _fn_wrappedOnly as wrappedOnly };"
        ));

        // Source Map v3 mantém linhas exatas após preamble e wrappers multilinhas
        let map_json = generated.source_map.expect("source map esperado");
        let mappings_key = "\"mappings\":\"";
        let start = map_json.find(mappings_key).unwrap() + mappings_key.len();
        let end = start + map_json[start..].find('"').unwrap();
        let pairs = decode_vlq_first_mapping_per_line(&map_json[start..end]);

        let gen_line_of = |needle: &str| {
            code.lines()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("linha não encontrada: {needle}\n{code}"))
        };
        let src_line_of = |needle: &str| {
            src.lines()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("linha fonte não encontrada: {needle}"))
        };

        assert!(pairs.contains(&(gen_line_of("const _fn_sumList ="), src_line_of("fn sumList("))));
        assert!(pairs.contains(&(gen_line_of("const _fn_scale ="), src_line_of("fn scale("))));
        assert!(pairs.contains(&(
            gen_line_of("const _fn_wrappedOnly ="),
            src_line_of("fn wrappedOnly(")
        )));
        assert!(pairs.contains(&(
            gen_line_of("async function _block_main("),
            src_line_of("main(")
        )));
        assert!(pairs.contains(&(
            gen_line_of("_local_r = (_fn_scale(3) + _fn_wrappedOnly(4));"),
            src_line_of("attribute:r = scale(3) + wrappedOnly(4)")
        )));
    }

    #[test]
    fn wasm_bridge_options_ignored_when_wasm_bytes_missing_or_empty() {
        let src = "\
fn f(num: x) -> num (
  return x + 1
)
main(
  vars(num: r)
  attribute:r = f(1)
)
load:main()
";
        let (program, ctx, _) = compile_src(src);
        let mut wrappers = HashMap::new();
        wrappers.insert("f".to_string(), "const _fn_f = () => 999;".to_string());

        for b64 in [None, Some(String::new())] {
            let opts = CodegenOptions {
                wasm_bytes_base64: b64,
                wasm_needs_oob_import: true,
                wasm_bridge_preamble: Some("let _wasmDepth = 0;".to_string()),
                wasm_fn_wrappers: Some(wrappers.clone()),
                ..Default::default()
            };
            let js = generate_with_options(&program, &ctx, crate::Target::Web, &opts).code;
            assert!(!js.contains("_wasmImports"));
            assert!(!js.contains("_wasmDepth"));
            assert!(!js.contains("999"));
            assert!(js.contains("function _fn_f("));
        }
    }
}
