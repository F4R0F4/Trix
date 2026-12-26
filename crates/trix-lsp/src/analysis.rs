use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, Diagnostic as LspDiagnostic,
    DiagnosticSeverity, Documentation, GotoDefinitionResponse, Hover, HoverContents,
    InsertTextFormat, Location, MarkupContent, MarkupKind, NumberOrString, Position,
    PublishDiagnosticsParams, Range, TextEdit, Url,
};
use trix::lexer::Span;
use trix::loader::{load_program_with_overlays, SourceFile, SourceMap};
use trix::parser::ast::{
    AccessStep, BlockDef, CallArg, Condition, Expr, ExprKind, FnDef, ForSource, Param, Program,
    Stmt, TopLevelItem, VarType,
};
use trix::semantic::symbols::{ExternFnInfo, ExternModuleInfo, StructInfo, SymbolTable};
use trix::Target;

use crate::completion;
use crate::position::{full_document_range, line_col_to_position, position_to_offset, span_to_range};

/// Normalizes a filesystem path: canonicalizes if it exists on disk, otherwise resolves
/// relative paths against `current_dir` and collapses `.` / `..` components lexically.
pub fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }

    let base = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut normalized = PathBuf::new();
    for comp in base.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(comp);
                }
            }
            other => normalized.push(other),
        }
    }
    normalized
}

pub fn uri_to_normalized_path(uri: &Url) -> Option<PathBuf> {
    uri.to_file_path().ok().map(|p| normalize_path(&p))
}

pub fn path_to_uri(path: &Path) -> Option<Url> {
    Url::from_file_path(normalize_path(path)).ok()
}

pub fn format_var_type(ty: &VarType) -> String {
    match ty {
        VarType::Num => "num".to_string(),
        VarType::Text => "text".to_string(),
        VarType::Char => "char".to_string(),
        VarType::Bool => "bool".to_string(),
        VarType::List(inner) => format!("list<{}>", format_var_type(inner)),
        VarType::Map(k, v) => format!("map<{}, {}>", format_var_type(k), format_var_type(v)),
        VarType::Struct(name) => name.clone(),
    }
}

struct CachedAnalysis {
    program: Program,
    source_map: SourceMap,
    symbols: SymbolTable,
}

#[derive(Debug, Clone)]
struct ScopeVar {
    var_type: VarType,
    kind: &'static str,
    span: Span,
}

#[derive(Debug, Default)]
struct LocalScope {
    vars: HashMap<String, ScopeVar>,
    in_fn: bool,
    enclosing_struct: Option<String>,
    enclosing_extern: Option<String>,
}

pub struct AnalysisState {
    overlays: HashMap<PathBuf, String>,
    open_paths: HashSet<PathBuf>,
    published_uris: HashSet<Url>,
    /// Diagnostics produced by each analyzed entry file.
    entry_diags: HashMap<PathBuf, HashMap<Url, Vec<LspDiagnostic>>>,
    /// Reverse import graph: `imported_path -> { entry_paths that depend on it }`.
    dependents: HashMap<PathBuf, HashSet<PathBuf>>,
    /// Forward import graph: `entry_path -> { imported_paths }`.
    dependencies: HashMap<PathBuf, HashSet<PathBuf>>,
    /// Last successfully parsed program + symbol table per file (for resilient completion/hover).
    last_valid: HashMap<PathBuf, Arc<CachedAnalysis>>,
}

impl Default for AnalysisState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnalysisState {
    pub fn new() -> Self {
        Self {
            overlays: HashMap::new(),
            open_paths: HashSet::new(),
            published_uris: HashSet::new(),
            entry_diags: HashMap::new(),
            dependents: HashMap::new(),
            dependencies: HashMap::new(),
            last_valid: HashMap::new(),
        }
    }

    pub fn did_open(&mut self, uri: &Url, text: String) -> Vec<PublishDiagnosticsParams> {
        let Some(path) = uri_to_normalized_path(uri) else {
            return Vec::new();
        };
        self.open_paths.insert(path.clone());
        self.overlays.insert(path.clone(), text);
        self.refresh_after_change(&path, false)
    }

    pub fn did_change(&mut self, uri: &Url, text: String) -> Vec<PublishDiagnosticsParams> {
        let Some(path) = uri_to_normalized_path(uri) else {
            return Vec::new();
        };
        self.open_paths.insert(path.clone());
        self.overlays.insert(path.clone(), text);
        self.refresh_after_change(&path, false)
    }

    pub fn did_save(&mut self, uri: &Url, text: Option<String>) -> Vec<PublishDiagnosticsParams> {
        let Some(path) = uri_to_normalized_path(uri) else {
            return Vec::new();
        };
        if let Some(new_text) = text {
            self.overlays.insert(path.clone(), new_text);
        }
        self.refresh_after_change(&path, false)
    }

    pub fn did_close(&mut self, uri: &Url) -> Vec<PublishDiagnosticsParams> {
        let Some(path) = uri_to_normalized_path(uri) else {
            return Vec::new();
        };
        self.open_paths.remove(&path);
        self.overlays.remove(&path);
        self.refresh_after_change(&path, true)
    }

    fn get_source_for_path(&self, path: &Path) -> Option<String> {
        let norm = normalize_path(path);
        if let Some(s) = self.overlays.get(&norm) {
            return Some(s.clone());
        }
        if let Some(s) = self.overlays.get(path) {
            return Some(s.clone());
        }
        fs::read_to_string(&norm).ok()
    }

    fn clear_dependencies_for(&mut self, entry: &Path) {
        if let Some(old_deps) = self.dependencies.remove(entry) {
            for dep in old_deps {
                if let Some(parents) = self.dependents.get_mut(&dep) {
                    parents.remove(entry);
                    if parents.is_empty() {
                        self.dependents.remove(&dep);
                    }
                }
            }
        }
    }

    fn set_dependencies_for(&mut self, entry: &Path, new_deps: HashSet<PathBuf>) {
        self.clear_dependencies_for(entry);
        let filtered: HashSet<PathBuf> = new_deps
            .into_iter()
            .filter(|dep| dep != entry)
            .collect();
        for dep in &filtered {
            self.dependents
                .entry(dep.clone())
                .or_default()
                .insert(entry.to_path_buf());
            // Stop treating a file as standalone entry once an open parent entry owns it.
            if self.entry_diags.contains_key(dep) && self.open_paths.contains(entry) {
                self.entry_diags.remove(dep);
            }
        }
        if !filtered.is_empty() {
            self.dependencies.insert(entry.to_path_buf(), filtered);
        }
    }

    fn refresh_after_change(
        &mut self,
        changed_path: &Path,
        was_closed: bool,
    ) -> Vec<PublishDiagnosticsParams> {
        let open_parents: Vec<PathBuf> = self
            .dependents
            .get(changed_path)
            .into_iter()
            .flat_map(|s| s.iter())
            .filter(|p| self.open_paths.contains(*p))
            .cloned()
            .collect();

        if was_closed {
            self.entry_diags.remove(changed_path);
            self.clear_dependencies_for(changed_path);
            for parent in open_parents {
                self.analyze_entry(&parent);
            }
        } else if !open_parents.is_empty() {
            self.entry_diags.remove(changed_path);
            for parent in open_parents {
                self.analyze_entry(&parent);
            }
        } else {
            self.analyze_entry(changed_path);
        }

        self.collect_diagnostic_notifications()
    }

    fn analyze_entry(&mut self, entry_path: &Path) {
        let entry_str = entry_path.to_string_lossy();
        let mut by_uri: HashMap<Url, Vec<LspDiagnostic>> = HashMap::new();
        let mut seen_deps: HashSet<PathBuf> = HashSet::new();

        match load_program_with_overlays(&entry_str, &self.overlays) {
            Err(load_err) => {
                for d in load_err.diagnostics {
                    let diag_path = if d.file.is_empty() {
                        entry_path.to_path_buf()
                    } else {
                        normalize_path(Path::new(&d.file))
                    };
                    seen_deps.insert(diag_path.clone());

                    let src = self.get_source_for_path(&diag_path).unwrap_or_default();
                    let start = line_col_to_position(&src, d.line, d.column);
                    let end = compute_error_end(&src, start);

                    let message = match d.hint {
                        Some(h) if !h.is_empty() => format!("{}\nhint: {h}", d.message),
                        _ => d.message,
                    };

                    if let Some(uri) = path_to_uri(&diag_path) {
                        by_uri.entry(uri).or_default().push(LspDiagnostic {
                            range: Range { start, end },
                            severity: Some(DiagnosticSeverity::ERROR),
                            code: Some(NumberOrString::String(d.code)),
                            source: Some("trix".to_string()),
                            message,
                            ..Default::default()
                        });
                    }
                }
            }
            Ok((program, source_map)) => {
                for sf in &source_map.files {
                    seen_deps.insert(normalize_path(Path::new(&sf.path)));
                }

                // Cache parsed AST + symbols for resilient hover/definition/completion even
                // while the user is mid-edit with a syntax error on the next keystroke.
                if let Ok(symbols) = SymbolTable::build(&program) {
                    let cached = Arc::new(CachedAnalysis {
                        program: program.clone(),
                        source_map: source_map.clone(),
                        symbols,
                    });
                    for sf in &source_map.files {
                        self.last_valid
                            .insert(normalize_path(Path::new(&sf.path)), Arc::clone(&cached));
                    }
                }

                let target = detect_analysis_target(&program);
                if let Err(sem_errors) = trix::semantic::analyze_for_target(&program, target) {
                    for err in sem_errors {
                        let (uri, range) = match source_map.locate_span(err.span) {
                            Some((sf, local_span)) => {
                                let p = normalize_path(Path::new(&sf.path));
                                let Some(uri) = path_to_uri(&p) else {
                                    continue;
                                };
                                (uri, span_to_range(&sf.source, local_span))
                            }
                            None => {
                                let Some(uri) = path_to_uri(entry_path) else {
                                    continue;
                                };
                                (
                                    uri,
                                    Range {
                                        start: Position {
                                            line: 0,
                                            character: 0,
                                        },
                                        end: Position {
                                            line: 0,
                                            character: 0,
                                        },
                                    },
                                )
                            }
                        };

                        let message = match err.hint {
                            Some(h) if !h.is_empty() => format!("{}\nhint: {h}", err.message),
                            _ => err.message,
                        };

                        by_uri.entry(uri).or_default().push(LspDiagnostic {
                            range,
                            severity: Some(DiagnosticSeverity::ERROR),
                            code: Some(NumberOrString::String(err.code.to_string())),
                            source: Some("trix".to_string()),
                            message,
                            ..Default::default()
                        });
                    }
                }
            }
        }

        self.set_dependencies_for(entry_path, seen_deps);
        self.entry_diags.insert(entry_path.to_path_buf(), by_uri);
    }

    fn collect_diagnostic_notifications(&mut self) -> Vec<PublishDiagnosticsParams> {
        let mut combined: HashMap<Url, Vec<LspDiagnostic>> = HashMap::new();
        for map in self.entry_diags.values() {
            for (uri, diags) in map {
                let target = combined.entry(uri.clone()).or_default();
                for d in diags {
                    if !target.iter().any(|existing| {
                        existing.range == d.range
                            && existing.code == d.code
                            && existing.message == d.message
                    }) {
                        target.push(d.clone());
                    }
                }
            }
        }

        let mut notifications = Vec::new();

        // Clear any URI that previously had diagnostics and no longer does.
        let prev_uris: Vec<Url> = self.published_uris.iter().cloned().collect();
        for uri in prev_uris {
            if !combined.contains_key(&uri) {
                self.published_uris.remove(&uri);
                notifications.push(PublishDiagnosticsParams {
                    uri,
                    diagnostics: Vec::new(),
                    version: None,
                });
            }
        }

        // Publish current diagnostics for all URIs with errors.
        for (uri, diagnostics) in combined {
            self.published_uris.insert(uri.clone());
            notifications.push(PublishDiagnosticsParams {
                uri,
                diagnostics,
                version: None,
            });
        }

        notifications
    }

    fn analysis_for_file(&self, file_path: &Path) -> Option<Arc<CachedAnalysis>> {
        let entry_path = self.preferred_entry_for(file_path);
        if let Ok((program, source_map)) =
            load_program_with_overlays(&entry_path.to_string_lossy(), &self.overlays)
        {
            if let Ok(symbols) = SymbolTable::build(&program) {
                return Some(Arc::new(CachedAnalysis {
                    program,
                    source_map,
                    symbols,
                }));
            }
        }

        if let Some(cached) = self.last_valid.get(file_path) {
            return Some(Arc::clone(cached));
        }
        self.last_valid.get(&entry_path).map(Arc::clone)
    }

    fn preferred_entry_for(&self, file_path: &Path) -> PathBuf {
        if let Some(parents) = self.dependents.get(file_path) {
            if let Some(open_parent) = parents.iter().find(|p| self.open_paths.contains(*p)) {
                return open_parent.clone();
            }
        }
        file_path.to_path_buf()
    }

    fn locate_file_in_source_map<'a>(
        source_map: &'a SourceMap,
        file_path: &Path,
    ) -> Option<&'a SourceFile> {
        let norm = normalize_path(file_path);
        source_map
            .files
            .iter()
            .find(|sf| normalize_path(Path::new(&sf.path)) == norm)
    }

    pub fn hover(&self, uri: &Url, position: Position) -> Option<Hover> {
        let file_path = uri_to_normalized_path(uri)?;
        let source = self.get_source_for_path(&file_path)?;
        let local_offset = position_to_offset(&source, position);
        let (word_start, word_end) = ident_bounds_at(&source, local_offset)?;
        let word = &source[word_start..word_end];

        let before = source[..word_start].trim_end();

        // Check `module:action` hover directly (works even when the file has syntax errors).
        if let Some(before_colon) = before.strip_suffix(':') {
            if let Some(module_name) = trailing_ident(before_colon) {
                if let Some(act) = completion::find_action(module_name, word) {
                    return Some(markdown_hover(&format!(
                        "```trix\n{}\n```\n\n{}",
                        act.signature, act.doc
                    )));
                }
            }
        }

        // Check hovering over a stdlib module name before `:`.
        if source[word_end..].starts_with(':') {
            if let Some(m) = completion::find_module(word) {
                return Some(markdown_hover(&format!("**`{}`**\n\n{}", m.name, m.doc)));
            }
        }

        let analysis = self.analysis_for_file(&file_path)?;
        let sf = Self::locate_file_in_source_map(&analysis.source_map, &file_path)?;
        let global_offset = sf.base_offset + local_offset;
        let scope = build_scope_at(&analysis.program, &analysis.symbols, global_offset);

        // Field access after `.` (e.g. `u.name`, `xs[0].name`).
        if let Some(before_dot) = before.strip_suffix('.') {
            let receiver_text = extract_receiver_before_dot(before_dot);
            if let Some(VarType::Struct(struct_name)) =
                resolve_expr_chain_type(receiver_text, &scope, &analysis.symbols)
            {
                if let Some(s_info) = analysis.symbols.structs.get(&struct_name) {
                    if let Some(field_ty) = s_info.field_map.get(word) {
                        return Some(markdown_hover(&format!(
                            "```trix\n{struct_name}.{word}: {}\n```",
                            format_var_type(field_ty)
                        )));
                    }
                }
            }
        }

        // `load:blockName` / `kill:blockName` / `attribute:varName` / `<extern_alias>:<fn>`.
        if let Some(before_colon) = before.strip_suffix(':') {
            if let Some(prefix) = trailing_ident(before_colon) {
                match prefix {
                    "load" | "kill" => {
                        if let Some(sig) = format_block_signature(word, &analysis.program, &analysis.symbols) {
                            return Some(markdown_hover(&format!("```trix\n{sig}\n```")));
                        }
                    }
                    "attribute" => {
                        return self.hover_variable(word, &scope, &analysis.symbols);
                    }
                    _ => {
                        if let Some(ext) = analysis.symbols.externs.get(prefix) {
                            if let Some(fn_info) = ext.functions.get(word) {
                                return Some(markdown_hover(&format_extern_fn_hover(
                                    ext, word, fn_info,
                                )));
                            }
                        }
                    }
                }
            }
        }

        // Inside an `extern` block on a declared function name.
        if let Some(ref alias) = scope.enclosing_extern {
            if let Some(ext) = analysis.symbols.externs.get(alias) {
                if let Some(fn_info) = ext.functions.get(word) {
                    return Some(markdown_hover(&format_extern_fn_hover(ext, word, fn_info)));
                }
            }
        }

        // Inside a `struct` definition body on a field name.
        if let Some(ref s_name) = scope.enclosing_struct {
            if let Some(s_info) = analysis.symbols.structs.get(s_name) {
                if let Some(field_ty) = s_info.field_map.get(word) {
                    return Some(markdown_hover(&format!(
                        "```trix\n{s_name}.{word}: {}\n```",
                        format_var_type(field_ty)
                    )));
                }
            }
        }

        // Local / param / for / catch variable.
        if let Some(info) = scope.vars.get(word) {
            return Some(markdown_hover(&format!(
                "```trix\n({}) {}: {word}\n```",
                info.kind,
                format_var_type(&info.var_type)
            )));
        }

        // Global variable (hidden inside pure `fn`).
        if !scope.in_fn {
            if let Some(var_info) = analysis.symbols.vars.get(word) {
                return Some(markdown_hover(&format!(
                    "```trix\n(global) {}: {word}\n```",
                    format_var_type(&var_info.var_type)
                )));
            }
        }

        // Pure function signature.
        if let Some(sig) = format_fn_signature(word, &analysis.program, &analysis.symbols) {
            return Some(markdown_hover(&format!("```trix\n{sig}\n```")));
        }

        // Block signature.
        if let Some(sig) = format_block_signature(word, &analysis.program, &analysis.symbols) {
            return Some(markdown_hover(&format!("```trix\n{sig}\n```")));
        }

        // Struct definition.
        if let Some(s_info) = analysis.symbols.structs.get(word) {
            return Some(markdown_hover(&format!(
                "```trix\n{}\n```",
                format_struct_def(word, s_info)
            )));
        }

        // Extern module alias.
        if let Some(ext) = analysis.symbols.externs.get(word) {
            return Some(markdown_hover(&format!(
                "```trix\n{}\n```",
                format_extern_module_def(ext)
            )));
        }

        None
    }

    fn hover_variable(
        &self,
        name: &str,
        scope: &LocalScope,
        symbols: &SymbolTable,
    ) -> Option<Hover> {
        if let Some(info) = scope.vars.get(name) {
            return Some(markdown_hover(&format!(
                "```trix\n({}) {}: {name}\n```",
                info.kind,
                format_var_type(&info.var_type)
            )));
        }
        if !scope.in_fn {
            if let Some(var_info) = symbols.vars.get(name) {
                return Some(markdown_hover(&format!(
                    "```trix\n(global) {}: {name}\n```",
                    format_var_type(&var_info.var_type)
                )));
            }
        }
        None
    }

    pub fn goto_definition(
        &self,
        uri: &Url,
        position: Position,
    ) -> Option<GotoDefinitionResponse> {
        let file_path = uri_to_normalized_path(uri)?;
        let source = self.get_source_for_path(&file_path)?;
        let local_offset = position_to_offset(&source, position);
        let (word_start, word_end) = ident_bounds_at(&source, local_offset)?;
        let word = &source[word_start..word_end];
        let before = source[..word_start].trim_end();

        let analysis = self.analysis_for_file(&file_path)?;
        let sf = Self::locate_file_in_source_map(&analysis.source_map, &file_path)?;
        let global_offset = sf.base_offset + local_offset;
        let scope = build_scope_at(&analysis.program, &analysis.symbols, global_offset);

        // Field access after `.` -> jump to struct field declaration.
        if let Some(before_dot) = before.strip_suffix('.') {
            let receiver_text = extract_receiver_before_dot(before_dot);
            if let Some(VarType::Struct(struct_name)) =
                resolve_expr_chain_type(receiver_text, &scope, &analysis.symbols)
            {
                if let Some(s_info) = analysis.symbols.structs.get(&struct_name) {
                    let target_span = s_info
                        .field_spans
                        .get(word)
                        .copied()
                        .unwrap_or(s_info.span);
                    return span_to_location(&analysis.source_map, target_span, Some(word))
                        .map(GotoDefinitionResponse::Scalar);
                }
            }
        }

        // `load:blockName` / `kill:blockName` / `attribute:varName`.
        if let Some(before_colon) = before.strip_suffix(':') {
            if let Some(prefix) = trailing_ident(before_colon) {
                match prefix {
                    "load" | "kill" => {
                        if let Some(&b_span) = analysis.symbols.block_spans.get(word) {
                            return span_to_location(&analysis.source_map, b_span, Some(word))
                                .map(GotoDefinitionResponse::Scalar);
                        }
                    }
                    "attribute" => {
                        let var_span = scope
                            .vars
                            .get(word)
                            .map(|v| v.span)
                            .or_else(|| {
                                if !scope.in_fn {
                                    analysis.symbols.vars.get(word).map(|v| v.span)
                                } else {
                                    None
                                }
                            });
                        if let Some(sp) = var_span {
                            return span_to_location(&analysis.source_map, sp, Some(word))
                                .map(GotoDefinitionResponse::Scalar);
                        }
                    }
                    _ => {
                        if let Some(ext) = analysis.symbols.externs.get(prefix) {
                            if let Some(fn_info) = ext.functions.get(word) {
                                return span_to_location(
                                    &analysis.source_map,
                                    fn_info.span,
                                    Some(word),
                                )
                                .map(GotoDefinitionResponse::Scalar);
                            }
                        }
                    }
                }
            }
        }

        // Local / param / for / catch variable.
        if let Some(info) = scope.vars.get(word) {
            return span_to_location(&analysis.source_map, info.span, Some(word))
                .map(GotoDefinitionResponse::Scalar);
        }

        // Global variable (hidden inside pure `fn`).
        if !scope.in_fn {
            if let Some(var_info) = analysis.symbols.vars.get(word) {
                return span_to_location(&analysis.source_map, var_info.span, Some(word))
                    .map(GotoDefinitionResponse::Scalar);
            }
        }

        // Function definition.
        if let Some(&f_span) = analysis.symbols.fn_spans.get(word) {
            return span_to_location(&analysis.source_map, f_span, Some(word))
                .map(GotoDefinitionResponse::Scalar);
        }

        // Block definition.
        if let Some(&b_span) = analysis.symbols.block_spans.get(word) {
            return span_to_location(&analysis.source_map, b_span, Some(word))
                .map(GotoDefinitionResponse::Scalar);
        }

        // Struct definition.
        if let Some(s_info) = analysis.symbols.structs.get(word) {
            return span_to_location(&analysis.source_map, s_info.span, Some(word))
                .map(GotoDefinitionResponse::Scalar);
        }

        // Extern module alias definition.
        if let Some(ext) = analysis.symbols.externs.get(word) {
            return span_to_location(&analysis.source_map, ext.span, Some(word))
                .map(GotoDefinitionResponse::Scalar);
        }

        None
    }

    pub fn completion(&self, uri: &Url, position: Position) -> Option<CompletionResponse> {
        let file_path = uri_to_normalized_path(uri)?;
        let source = self.get_source_for_path(&file_path)?;
        let local_offset = position_to_offset(&source, position);
        let prefix_start = ident_prefix_start(&source, local_offset);
        let before = &source[..prefix_start];

        // Triggered after `:`: stdlib module actions or `load:`/`kill:` block names.
        if let Some(before_colon) = before.strip_suffix(':') {
            if let Some(module_or_kw) = trailing_ident(before_colon) {
                if let Some(items) = completion::module_action_completions(module_or_kw) {
                    return Some(CompletionResponse::Array(items));
                }

                if matches!(module_or_kw, "load" | "kill") {
                    if let Some(analysis) = self.analysis_for_file(&file_path) {
                        let items = block_completions(
                            module_or_kw,
                            &analysis.program,
                            &analysis.symbols,
                        );
                        return Some(CompletionResponse::Array(items));
                    }
                }

                if let Some(analysis) = self.analysis_for_file(&file_path) {
                    if let Some(ext) = analysis.symbols.externs.get(module_or_kw) {
                        return Some(CompletionResponse::Array(extern_action_completions(ext)));
                    }
                }
            }
        }

        let analysis_opt = self.analysis_for_file(&file_path);

        // Triggered after `.`: resolve receiver type and suggest struct fields.
        if let Some(before_dot) = before.strip_suffix('.') {
            if let Some(analysis) = &analysis_opt {
                let scope = Self::locate_file_in_source_map(&analysis.source_map, &file_path)
                    .map(|sf| {
                        build_scope_at(
                            &analysis.program,
                            &analysis.symbols,
                            sf.base_offset + local_offset,
                        )
                    })
                    .unwrap_or_default();

                let receiver_text = extract_receiver_before_dot(before_dot);
                if let Some(VarType::Struct(struct_name)) =
                    resolve_expr_chain_type(receiver_text, &scope, &analysis.symbols)
                {
                    if let Some(s_info) = analysis.symbols.structs.get(&struct_name) {
                        let items = s_info
                            .fields
                            .iter()
                            .map(|(fname, fty)| CompletionItem {
                                label: fname.clone(),
                                kind: Some(CompletionItemKind::FIELD),
                                detail: Some(format_var_type(fty)),
                                ..Default::default()
                            })
                            .collect();
                        return Some(CompletionResponse::Array(items));
                    }
                }
            }
            return Some(CompletionResponse::Array(Vec::new()));
        }

        // General completion: symbols in scope + stdlib modules + snippets + types + keywords.
        let mut items: Vec<CompletionItem> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        if let Some(analysis) = &analysis_opt {
            let scope = Self::locate_file_in_source_map(&analysis.source_map, &file_path)
                .map(|sf| {
                    build_scope_at(
                        &analysis.program,
                        &analysis.symbols,
                        sf.base_offset + local_offset,
                    )
                })
                .unwrap_or_default();

            // Locals / params / for / catch.
            for (name, info) in &scope.vars {
                if seen.insert(name.clone()) {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::VARIABLE),
                        detail: Some(format!("({}) {}", info.kind, format_var_type(&info.var_type))),
                        ..Default::default()
                    });
                }
            }

            // Globals (hidden inside pure `fn`).
            if !scope.in_fn {
                for (name, info) in &analysis.symbols.vars {
                    if seen.insert(name.clone()) {
                        items.push(CompletionItem {
                            label: name.clone(),
                            kind: Some(CompletionItemKind::VARIABLE),
                            detail: Some(format!("(global) {}", format_var_type(&info.var_type))),
                            ..Default::default()
                        });
                    }
                }
            }

            // Functions.
            let mut fn_names: Vec<&String> = analysis.symbols.functions.keys().collect();
            fn_names.sort();
            for name in fn_names {
                if seen.insert(name.clone()) {
                    let sig = format_fn_signature(name, &analysis.program, &analysis.symbols);
                    let snippet = fn_snippet(name, &analysis.program, &analysis.symbols);
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::FUNCTION),
                        detail: sig,
                        insert_text: Some(snippet),
                        insert_text_format: Some(InsertTextFormat::SNIPPET),
                        ..Default::default()
                    });
                }
            }

            // Blocks.
            let mut block_names: Vec<&String> = analysis.symbols.blocks.keys().collect();
            block_names.sort();
            for name in block_names {
                if seen.insert(name.clone()) {
                    let sig = format_block_signature(name, &analysis.program, &analysis.symbols);
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::EVENT),
                        detail: sig,
                        ..Default::default()
                    });
                }
            }

            // Structs.
            let mut struct_names: Vec<&String> = analysis.symbols.structs.keys().collect();
            struct_names.sort();
            for name in struct_names {
                if seen.insert(name.clone()) {
                    let s_info = &analysis.symbols.structs[name];
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::STRUCT),
                        detail: Some(format!("struct ({} campos)", s_info.fields.len())),
                        documentation: Some(Documentation::MarkupContent(MarkupContent {
                            kind: MarkupKind::Markdown,
                            value: format!("```trix\n{}\n```", format_struct_def(name, s_info)),
                        })),
                        ..Default::default()
                    });
                }
            }

            // Extern module aliases (hidden inside pure `fn`).
            if !scope.in_fn {
                let mut extern_names: Vec<&String> = analysis.symbols.externs.keys().collect();
                extern_names.sort();
                for alias in extern_names {
                    if seen.insert(alias.clone()) {
                        let ext = &analysis.symbols.externs[alias];
                        items.push(CompletionItem {
                            label: alias.clone(),
                            kind: Some(CompletionItemKind::MODULE),
                            detail: Some(format!("extern '{}' as {}", ext.specifier, ext.alias)),
                            documentation: Some(Documentation::MarkupContent(MarkupContent {
                                kind: MarkupKind::Markdown,
                                value: format!("```trix\n{}\n```", format_extern_module_def(ext)),
                            })),
                            ..Default::default()
                        });
                    }
                }
            }
        }

        for item in completion::directive_snippets() {
            if seen.insert(item.label.clone()) {
                items.push(item);
            }
        }
        for item in completion::module_name_completions() {
            if seen.insert(item.label.clone()) {
                items.push(item);
            }
        }
        for item in completion::builtin_type_completions() {
            if seen.insert(item.label.clone()) {
                items.push(item);
            }
        }
        for item in completion::keyword_completions() {
            if seen.insert(item.label.clone()) {
                items.push(item);
            }
        }

        Some(CompletionResponse::Array(items))
    }

    pub fn format(&self, uri: &Url) -> Vec<TextEdit> {
        let Some(file_path) = uri_to_normalized_path(uri) else {
            return Vec::new();
        };
        let Some(source) = self.get_source_for_path(&file_path) else {
            return Vec::new();
        };

        match trix::formatter::format_source(&source) {
            Ok(formatted) if formatted != source => vec![TextEdit {
                range: full_document_range(&source),
                new_text: formatted,
            }],
            _ => Vec::new(),
        }
    }
}

fn markdown_hover(value: &str) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: value.to_string(),
        }),
        range: None,
    }
}

/// Auto-detects the semantic analysis target for editor friendliness:
/// programs that use `dom:*` without any Node-only calls (`file:*` or `console:read*`)
/// are analyzed against `Target::Web` so browser/desktop apps do not produce false-positive `E039`.
fn detect_analysis_target(program: &Program) -> Target {
    let mut scan = TargetScan::default();
    for item in &program.items {
        match item {
            TopLevelItem::Block(b) => scan.stmts(&b.body),
            TopLevelItem::FnDef(f) => scan.stmts(&f.body),
            TopLevelItem::Stmt(s) => scan.stmt(s),
            TopLevelItem::Import { .. }
            | TopLevelItem::ExternBlock(_)
            | TopLevelItem::VarsBlock(_)
            | TopLevelItem::StructDef(_) => {}
        }
    }
    if scan.has_dom && !scan.has_node_only {
        Target::Web
    } else {
        Target::Node
    }
}

#[derive(Default)]
struct TargetScan {
    has_dom: bool,
    has_node_only: bool,
}

impl TargetScan {
    fn record_call(&mut self, module: &str, action: &str) {
        if module == "dom" {
            self.has_dom = true;
        } else if module == "file" || (module == "console" && action.starts_with("read")) {
            self.has_node_only = true;
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::LocalVars { .. } | Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Kill { .. } => {}
            Stmt::Attribute { value, .. } => self.expr(value),
            Stmt::AttributeIndex { index, value, .. } => {
                self.expr(index);
                self.expr(value);
            }
            Stmt::AttributePath { steps, value, .. } => {
                for step in steps {
                    if let AccessStep::Index(idx) = step {
                        self.expr(idx);
                    }
                }
                self.expr(value);
            }
            Stmt::LetFormula { expr, .. } => self.expr(expr),
            Stmt::Load { args, .. } => {
                for arg in args {
                    self.expr(arg);
                }
            }
            Stmt::Call {
                module,
                action,
                args,
                ..
            } => {
                self.record_call(module, action);
                self.call_args(args);
            }
            Stmt::Pipe { steps, .. } => self.stmts(steps),
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                self.condition(condition);
                self.stmts(then_body);
                if let Some(eb) = else_body {
                    self.stmts(eb);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.condition(condition);
                self.stmts(body);
            }
            Stmt::For { source, body, .. } => {
                match source {
                    ForSource::Range { start, end } => {
                        self.expr(start);
                        self.expr(end);
                    }
                    ForSource::Iterable(e) => self.expr(e),
                }
                self.stmts(body);
            }
            Stmt::Return { value, .. } | Stmt::Throw { value, .. } => self.expr(value),
            Stmt::TryCatch {
                try_body,
                catch_body,
                ..
            } => {
                self.stmts(try_body);
                self.stmts(catch_body);
            }
        }
    }

    fn condition(&mut self, cond: &Condition) {
        match cond {
            Condition::Expr(e) => self.expr(e),
            Condition::Distributed { value, .. } => self.expr(value),
        }
    }

    fn call_args(&mut self, args: &[CallArg]) {
        for arg in args {
            match arg {
                CallArg::Expr(e) => self.expr(e),
                CallArg::Interpolated(parts) => {
                    for p in parts {
                        self.expr(p);
                    }
                }
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Number(_)
            | ExprKind::StringLit(_)
            | ExprKind::Bool(_)
            | ExprKind::Ident(_) => {}
            ExprKind::Unary { expr, .. } => self.expr(expr),
            ExprKind::Call {
                module,
                action,
                args,
            } => {
                self.record_call(module, action);
                self.call_args(args);
            }
            ExprKind::FnCall { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::ListLit(elems) => {
                for e in elems {
                    self.expr(e);
                }
            }
            ExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Index { target, index } => {
                self.expr(target);
                self.expr(index);
            }
            ExprKind::StructLit { fields, .. } => {
                for (_, v) in fields {
                    self.expr(v);
                }
            }
            ExprKind::FieldAccess { target, .. } => self.expr(target),
        }
    }
}

fn compute_error_end(source: &str, start: Position) -> Position {
    let start_off = position_to_offset(source, start);
    let mut end_off = start_off;
    for ch in source[start_off..].chars() {
        if ch == '\n' || ch == '\r' {
            break;
        }
        end_off += ch.len_utf8();
        if !is_ident_char(ch) {
            break;
        }
    }
    if end_off == start_off {
        start
    } else {
        crate::position::offset_to_position(source, end_off)
    }
}

fn span_to_location(
    source_map: &SourceMap,
    global_span: Span,
    ident_hint: Option<&str>,
) -> Option<Location> {
    let (sf, local_span) = source_map.locate_span(global_span)?;
    let refined = match ident_hint {
        Some(name) => refine_ident_span(&sf.source, local_span, name),
        None => local_span,
    };
    let uri = path_to_uri(Path::new(&sf.path))?;
    let range = span_to_range(&sf.source, refined);
    Some(Location { uri, range })
}

/// Refines a declaration span (e.g. `num: a, b` or `fn add(...)`) to point at the exact identifier token.
fn refine_ident_span(source: &str, span: Span, name: &str) -> Span {
    let start = span.start.min(source.len());
    let end = span.end.min(source.len());
    if start >= end || !source.is_char_boundary(start) || !source.is_char_boundary(end) {
        return span;
    }
    let slice = &source[start..end];
    let mut search_from = 0usize;
    while let Some(rel) = slice[search_from..].find(name) {
        let abs_start = start + search_from + rel;
        let abs_end = abs_start + name.len();
        let before_ok = source[..abs_start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_ident_char(c));
        let after_ok = source[abs_end..]
            .chars()
            .next()
            .is_none_or(|c| !is_ident_char(c));
        if before_ok && after_ok {
            return Span {
                start: abs_start,
                end: abs_end,
            };
        }
        search_from += rel + name.len();
    }
    span
}

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn ident_prefix_start(source: &str, offset: usize) -> usize {
    let clamped = offset.min(source.len());
    let mut start = clamped;
    for (idx, ch) in source[..clamped].char_indices().rev() {
        if is_ident_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    start
}

fn ident_bounds_at(source: &str, offset: usize) -> Option<(usize, usize)> {
    let clamped = offset.min(source.len());
    let anchor = if source[clamped..].chars().next().is_some_and(is_ident_char) {
        clamped
    } else if let Some((idx, ch)) = source[..clamped].char_indices().next_back() {
        if is_ident_char(ch) {
            idx
        } else {
            return None;
        }
    } else {
        return None;
    };

    let mut start = anchor;
    for (idx, ch) in source[..anchor].char_indices().rev() {
        if is_ident_char(ch) {
            start = idx;
        } else {
            break;
        }
    }

    let mut end = anchor;
    for (idx, ch) in source[anchor..].char_indices() {
        if is_ident_char(ch) {
            end = anchor + idx + ch.len_utf8();
        } else {
            break;
        }
    }

    if start < end {
        Some((start, end))
    } else {
        None
    }
}

fn trailing_ident(text: &str) -> Option<&str> {
    let trimmed = text.trim_end();
    let end = trimmed.len();
    let mut start = end;
    for (idx, ch) in trimmed.char_indices().rev() {
        if is_ident_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    if start < end {
        Some(&trimmed[start..end])
    } else {
        None
    }
}

/// Scans backwards from immediately before `.` to capture the full receiver expression
/// (e.g. `u`, `app.items[0]`, `byId[id]`, `getUser(a, b)`).
fn extract_receiver_before_dot(before_dot: &str) -> &str {
    let bytes = before_dot.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    let mut i = end;
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;

    while i > 0 {
        // Walk back one UTF-8 character safely.
        let ch = before_dot[..i].chars().next_back().unwrap();
        let ch_len = ch.len_utf8();

        if paren_depth > 0 {
            if ch == ')' {
                paren_depth += 1;
            } else if ch == '(' {
                paren_depth -= 1;
            }
            i -= ch_len;
            continue;
        }

        if bracket_depth > 0 {
            if ch == ']' {
                bracket_depth += 1;
            } else if ch == '[' {
                bracket_depth -= 1;
            }
            i -= ch_len;
            continue;
        }

        match ch {
            ')' => {
                paren_depth += 1;
                i -= ch_len;
            }
            ']' => {
                bracket_depth += 1;
                i -= ch_len;
            }
            '.' => {
                i -= ch_len;
            }
            c if is_ident_char(c) => {
                i -= ch_len;
            }
            _ => break,
        }
    }

    before_dot[i..end].trim()
}

/// Resolves the `VarType` of a receiver expression chain like:
/// `u`, `app.items[0]`, `byId[id]`, `getUser(x)`, `getUsers()[0]`.
fn resolve_expr_chain_type(
    expr_text: &str,
    scope: &LocalScope,
    symbols: &SymbolTable,
) -> Option<VarType> {
    let mut s = expr_text.trim();
    if s.is_empty() {
        return None;
    }

    // Unwrap outer matching parentheses if present.
    while s.starts_with('(') && s.ends_with(')') && matching_paren_end(s) == Some(s.len() - 1) {
        s = s[1..s.len() - 1].trim();
    }

    // Read base identifier.
    let base_end = s
        .char_indices()
        .find(|&(_, ch)| !is_ident_char(ch))
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    if base_end == 0 {
        return None;
    }
    let base_name = &s[..base_end];
    let mut rest = s[base_end..].trim_start();

    let mut current_ty = if rest.starts_with('(') {
        let close = matching_paren_end(rest)?;
        rest = rest[close + 1..].trim_start();
        symbols.functions.get(base_name)?.return_type.clone()
    } else {
        scope
            .vars
            .get(base_name)
            .map(|v| v.var_type.clone())
            .or_else(|| {
                if !scope.in_fn {
                    symbols.vars.get(base_name).map(|v| v.var_type.clone())
                } else {
                    None
                }
            })?
    };

    // Walk postfix `.field` and `[...]` steps.
    while !rest.is_empty() {
        if let Some(after_dot) = rest.strip_prefix('.') {
            let field_end = after_dot
                .char_indices()
                .find(|&(_, ch)| !is_ident_char(ch))
                .map(|(idx, _)| idx)
                .unwrap_or(after_dot.len());
            if field_end == 0 {
                return None;
            }
            let field_name = &after_dot[..field_end];
            rest = after_dot[field_end..].trim_start();

            current_ty = match current_ty {
                VarType::Struct(s_name) => symbols
                    .structs
                    .get(&s_name)?
                    .field_map
                    .get(field_name)?
                    .clone(),
                _ => return None,
            };
        } else if rest.starts_with('[') {
            let close = matching_bracket_end(rest)?;
            rest = rest[close + 1..].trim_start();

            current_ty = match current_ty {
                VarType::List(inner) => *inner,
                VarType::Map(_, val) => *val,
                _ => return None,
            };
        } else {
            return None;
        }
    }

    Some(current_ty)
}

fn matching_paren_end(s: &str) -> Option<usize> {
    matching_delim_end(s, '(', ')')
}

fn matching_bracket_end(s: &str) -> Option<usize> {
    matching_delim_end(s, '[', ']')
}

fn matching_delim_end(s: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_string = false;
            }
            continue;
        }
        if ch == '\'' {
            in_string = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn find_fn_def<'a>(program: &'a Program, name: &str) -> Option<&'a FnDef> {
    program.items.iter().find_map(|item| match item {
        TopLevelItem::FnDef(f) if f.name == name => Some(f),
        _ => None,
    })
}

fn find_block_def<'a>(program: &'a Program, name: &str) -> Option<&'a BlockDef> {
    program.items.iter().find_map(|item| match item {
        TopLevelItem::Block(b) if b.name == name => Some(b),
        _ => None,
    })
}

fn format_params_from_ast(params: &[Param]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", format_var_type(&p.var_type), p.name))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_fn_signature(name: &str, program: &Program, symbols: &SymbolTable) -> Option<String> {
    let sig = symbols.functions.get(name)?;
    let params_str = match find_fn_def(program, name) {
        Some(f) => format_params_from_ast(&f.params),
        None => sig
            .params
            .iter()
            .map(format_var_type)
            .collect::<Vec<_>>()
            .join(", "),
    };
    Some(format!(
        "fn {name}({params_str}) -> {}",
        format_var_type(&sig.return_type)
    ))
}

fn fn_snippet(name: &str, program: &Program, symbols: &SymbolTable) -> String {
    let params: Vec<String> = match find_fn_def(program, name) {
        Some(f) => f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| format!("${{{}:{}}}", i + 1, p.name))
            .collect(),
        None => symbols
            .functions
            .get(name)
            .map(|sig| {
                sig.params
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| format!("${{{}:{}}}", i + 1, format_var_type(ty)))
                    .collect()
            })
            .unwrap_or_default(),
    };
    format!("{name}({})", params.join(", "))
}

fn format_block_signature(name: &str, program: &Program, symbols: &SymbolTable) -> Option<String> {
    let param_types = symbols.blocks.get(name)?;
    let params_str = match find_block_def(program, name) {
        Some(b) => format_params_from_ast(&b.params),
        None => param_types
            .iter()
            .map(format_var_type)
            .collect::<Vec<_>>()
            .join(", "),
    };
    Some(format!("{name}({params_str})"))
}

fn block_completions(
    directive: &str,
    program: &Program,
    symbols: &SymbolTable,
) -> Vec<CompletionItem> {
    let mut names: Vec<&String> = symbols.blocks.keys().collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let sig = format_block_signature(name, program, symbols);
            let insert_text = if directive == "kill" {
                format!("{name}()")
            } else {
                let params: Vec<String> = match find_block_def(program, name) {
                    Some(b) => b
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, p)| format!("${{{}:{}}}", i + 1, p.name))
                        .collect(),
                    None => Vec::new(),
                };
                format!("{name}({})", params.join(", "))
            };
            CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::EVENT),
                detail: sig,
                insert_text: Some(insert_text),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            }
        })
        .collect()
}

fn format_struct_def(name: &str, info: &StructInfo) -> String {
    if info.fields.is_empty() {
        return format!("struct {name}()");
    }
    let body = info
        .fields
        .iter()
        .map(|(fname, fty)| format!("  {}: {fname}", format_var_type(fty)))
        .collect::<Vec<_>>()
        .join("\n");
    format!("struct {name}(\n{body}\n)")
}

fn format_extern_fn_signature(fn_name: &str, info: &ExternFnInfo) -> String {
    let prefix = if info.is_async { "async fn" } else { "fn" };
    let params = info
        .params
        .iter()
        .map(|(pname, pty)| format!("{}: {pname}", format_var_type(pty)))
        .collect::<Vec<_>>()
        .join(", ");
    match &info.return_type {
        Some(rt) => format!("{prefix} {fn_name}({params}) -> {}", format_var_type(rt)),
        None => format!("{prefix} {fn_name}({params})"),
    }
}

fn format_extern_module_def(ext: &ExternModuleInfo) -> String {
    if ext.order.is_empty() {
        return format!("extern '{}' as {} ()", ext.specifier, ext.alias);
    }
    let body = ext
        .order
        .iter()
        .filter_map(|fname| {
            ext.functions
                .get(fname)
                .map(|info| format!("  {}", format_extern_fn_signature(fname, info)))
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("extern '{}' as {} (\n{body}\n)", ext.specifier, ext.alias)
}

fn format_extern_fn_hover(ext: &ExternModuleInfo, fn_name: &str, info: &ExternFnInfo) -> String {
    let sig = format_extern_fn_signature(fn_name, info);
    let ret_note = if info.return_type.is_none() {
        " -> void"
    } else {
        ""
    };
    format!(
        "```trix\n{sig}{ret_note}\n```\n\nExterno de `extern '{}' as {}` (`{}:{}`).",
        ext.specifier, ext.alias, ext.alias, fn_name
    )
}

fn extern_action_completions(ext: &ExternModuleInfo) -> Vec<CompletionItem> {
    ext.order
        .iter()
        .filter_map(|fname| {
            let info = ext.functions.get(fname)?;
            let sig = format_extern_fn_signature(fname, info);
            let detail = match &info.return_type {
                Some(_) => sig.clone(),
                None => format!("{sig} -> void"),
            };
            let params: Vec<String> = info
                .params
                .iter()
                .enumerate()
                .map(|(i, (pname, _))| format!("${{{}:{}}}", i + 1, pname))
                .collect();
            let snippet = format!("{fname}({})", params.join(", "));
            Some(CompletionItem {
                label: fname.clone(),
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some(detail),
                documentation: Some(Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: format_extern_fn_hover(ext, fname, info),
                })),
                insert_text: Some(snippet),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            })
        })
        .collect()
}

fn build_scope_at(program: &Program, symbols: &SymbolTable, global_offset: usize) -> LocalScope {
    let mut scope = LocalScope::default();

    for item in &program.items {
        match item {
            TopLevelItem::StructDef(s) => {
                if s.span.start <= global_offset && global_offset <= s.span.end {
                    scope.enclosing_struct = Some(s.name.clone());
                    return scope;
                }
            }
            TopLevelItem::Block(b) => {
                if b.span.start <= global_offset && global_offset <= b.span.end {
                    scope.in_fn = false;
                    for p in &b.params {
                        scope.vars.insert(
                            p.name.clone(),
                            ScopeVar {
                                var_type: p.var_type.clone(),
                                kind: "parâmetro",
                                span: p.span,
                            },
                        );
                    }
                    collect_scope_stmts(&b.body, global_offset, symbols, &mut scope);
                    return scope;
                }
            }
            TopLevelItem::FnDef(f) => {
                if f.span.start <= global_offset && global_offset <= f.span.end {
                    scope.in_fn = true;
                    for p in &f.params {
                        scope.vars.insert(
                            p.name.clone(),
                            ScopeVar {
                                var_type: p.var_type.clone(),
                                kind: "parâmetro",
                                span: p.span,
                            },
                        );
                    }
                    collect_scope_stmts(&f.body, global_offset, symbols, &mut scope);
                    return scope;
                }
            }
            TopLevelItem::ExternBlock(ext) => {
                if ext.span.start <= global_offset && global_offset <= ext.span.end {
                    scope.enclosing_extern = Some(ext.alias.clone());
                    return scope;
                }
            }
            TopLevelItem::VarsBlock(_) | TopLevelItem::Import { .. } | TopLevelItem::Stmt(_) => {}
        }
    }

    scope
}

fn collect_scope_stmts(
    stmts: &[Stmt],
    global_offset: usize,
    symbols: &SymbolTable,
    scope: &mut LocalScope,
) {
    for stmt in stmts {
        match stmt {
            Stmt::LocalVars { decls, .. } => {
                for decl in decls {
                    for name in &decl.names {
                        scope.vars.insert(
                            name.clone(),
                            ScopeVar {
                                var_type: decl.var_type.clone(),
                                kind: "local",
                                span: decl.span,
                            },
                        );
                    }
                }
            }
            Stmt::For {
                var,
                source,
                body,
                span,
            } => {
                if span.start <= global_offset && global_offset <= span.end {
                    let iter_ty = match source {
                        ForSource::Range { .. } => VarType::Num,
                        ForSource::Iterable(expr) => match infer_expr_type(expr, scope, symbols) {
                            Some(VarType::List(inner)) => *inner,
                            _ => VarType::Num,
                        },
                    };
                    scope.vars.insert(
                        var.clone(),
                        ScopeVar {
                            var_type: iter_ty,
                            kind: "for",
                            span: *span,
                        },
                    );
                    collect_scope_stmts(body, global_offset, symbols, scope);
                }
            }
            Stmt::TryCatch {
                try_body,
                err_var,
                catch_body,
                span,
            } => {
                if span.start <= global_offset && global_offset <= span.end {
                    collect_scope_stmts(try_body, global_offset, symbols, scope);
                    let in_catch = catch_body
                        .first()
                        .is_some_and(|first| global_offset >= stmt_span(first).start)
                        || try_body
                            .last()
                            .is_some_and(|last| global_offset > stmt_span(last).end);
                    if in_catch {
                        scope.vars.insert(
                            err_var.clone(),
                            ScopeVar {
                                var_type: VarType::Text,
                                kind: "catch",
                                span: *span,
                            },
                        );
                        collect_scope_stmts(catch_body, global_offset, symbols, scope);
                    }
                }
            }
            Stmt::If {
                then_body,
                else_body,
                span,
                ..
            } => {
                if span.start <= global_offset && global_offset <= span.end {
                    collect_scope_stmts(then_body, global_offset, symbols, scope);
                    if let Some(eb) = else_body {
                        collect_scope_stmts(eb, global_offset, symbols, scope);
                    }
                }
            }
            Stmt::While { body, span, .. } => {
                if span.start <= global_offset && global_offset <= span.end {
                    collect_scope_stmts(body, global_offset, symbols, scope);
                }
            }
            Stmt::Pipe { steps, span } => {
                if span.start <= global_offset && global_offset <= span.end {
                    collect_scope_stmts(steps, global_offset, symbols, scope);
                }
            }
            Stmt::Attribute { .. }
            | Stmt::AttributeIndex { .. }
            | Stmt::AttributePath { .. }
            | Stmt::LetFormula { .. }
            | Stmt::Load { .. }
            | Stmt::Kill { .. }
            | Stmt::Call { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::Return { .. }
            | Stmt::Throw { .. } => {}
        }
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::LocalVars { span, .. }
        | Stmt::Attribute { span, .. }
        | Stmt::AttributeIndex { span, .. }
        | Stmt::AttributePath { span, .. }
        | Stmt::LetFormula { span, .. }
        | Stmt::Load { span, .. }
        | Stmt::Kill { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::Pipe { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Return { span, .. }
        | Stmt::TryCatch { span, .. }
        | Stmt::Throw { span, .. } => *span,
    }
}

fn infer_expr_type(expr: &Expr, scope: &LocalScope, symbols: &SymbolTable) -> Option<VarType> {
    match &expr.kind {
        ExprKind::Number(_) => Some(VarType::Num),
        ExprKind::StringLit(_) => Some(VarType::Text),
        ExprKind::Bool(_) => Some(VarType::Bool),
        ExprKind::Ident(name) => scope
            .vars
            .get(name)
            .map(|v| v.var_type.clone())
            .or_else(|| {
                if !scope.in_fn {
                    symbols.vars.get(name).map(|v| v.var_type.clone())
                } else {
                    None
                }
            }),
        ExprKind::FnCall { name, .. } => symbols.functions.get(name).map(|s| s.return_type.clone()),
        ExprKind::StructLit { name, .. } => Some(VarType::Struct(name.clone())),
        ExprKind::FieldAccess { target, field } => {
            if let Some(VarType::Struct(s_name)) = infer_expr_type(target, scope, symbols) {
                symbols
                    .structs
                    .get(&s_name)
                    .and_then(|s| s.field_map.get(field))
                    .cloned()
            } else {
                None
            }
        }
        ExprKind::Index { target, .. } => match infer_expr_type(target, scope, symbols)? {
            VarType::List(inner) => Some(*inner),
            VarType::Map(_, val) => Some(*val),
            _ => None,
        },
        ExprKind::ListLit(elems) => elems
            .first()
            .and_then(|e| infer_expr_type(e, scope, symbols))
            .map(|t| VarType::List(Box::new(t))),
        ExprKind::MapLit(entries) => {
            let (k, v) = entries.first()?;
            Some(VarType::Map(
                Box::new(infer_expr_type(k, scope, symbols)?),
                Box::new(infer_expr_type(v, scope, symbols)?),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "trix_lsp_test_{name}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolves_chained_receiver_types() {
        let src = "\
struct Item(
  text: title
  num: price
)
struct App(
  list<Item>: items
  map<text, Item>: byId
)
vars(
  App: app
)
fn getItem() -> Item (
  return Item()
)
";
        let dir = temp_dir("receiver");
        let file = dir.join("main.txr");
        fs::write(&file, src).unwrap();

        let mut state = AnalysisState::new();
        let uri = Url::from_file_path(&file).unwrap();
        let diags = state.did_open(&uri, src.to_string());
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

        let analysis = state.analysis_for_file(&normalize_path(&file)).unwrap();
        let scope = LocalScope::default();
        assert_eq!(
            resolve_expr_chain_type("app", &scope, &analysis.symbols),
            Some(VarType::Struct("App".to_string()))
        );
        assert_eq!(
            resolve_expr_chain_type("app.items[0]", &scope, &analysis.symbols),
            Some(VarType::Struct("Item".to_string()))
        );
        assert_eq!(
            resolve_expr_chain_type("app.byId['k']", &scope, &analysis.symbols),
            Some(VarType::Struct("Item".to_string()))
        );
        assert_eq!(
            resolve_expr_chain_type("getItem()", &scope, &analysis.symbols),
            Some(VarType::Struct("Item".to_string()))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clears_stale_diagnostics_on_imported_file_fix() {
        let dir = temp_dir("multifile");
        let models = dir.join("models.txr");
        let main = dir.join("main.txr");

        fs::write(&models, "struct User(\n  text: name\n)\n").unwrap();
        let main_src = "import './models.txr'\nvars(\n  User: u\n)\nmain(\n  attribute:u.name = 'Ana'\n)\n";
        fs::write(&main, main_src).unwrap();

        let models_uri = Url::from_file_path(&models).unwrap();
        let main_uri = Url::from_file_path(&main).unwrap();

        let mut state = AnalysisState::new();
        state.did_open(&main_uri, main_src.to_string());

        // Introduce an error in the imported file via unsaved overlay.
        let bad_models = "struct User(\n  num: name\n)\n";
        let diags = state.did_open(&models_uri, bad_models.to_string());
        assert!(!diags.is_empty(), "expected diagnostic for type mismatch");

        // Now fix the imported file: diagnostics must be cleared for every previously published URI.
        let good_models = "struct User(\n  text: name\n)\n";
        let cleared = state.did_change(&models_uri, good_models.to_string());
        assert!(
            cleared.iter().all(|p| p.diagnostics.is_empty()),
            "expected cleared diagnostics, got: {cleared:?}"
        );
        assert!(state.published_uris.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hover_definition_completion_and_format_work_across_files() {
        let dir = temp_dir("features");
        let models = dir.join("models.txr");
        let main = dir.join("main.txr");

        let models_src = "struct User(\n  text: name\n  num: age\n)\n\nfn greet(User: u) -> text (\n  return u.name\n)\n";
        let main_src = "\
import './models.txr'
vars(
  User: current
  list<User>: users
  map<text, User>: byId
)
main(
  vars(num: count)
  attribute:current.name = 'Ana'
  attribute:count = 1
  for (i in 0..3) (
    console:printLine(i)
  )
  try (
    console:printLine(users[0].name)
  ) catch (err) (
    console:printLine(err)
  )
)
";
        fs::write(&models, models_src).unwrap();
        fs::write(&main, main_src).unwrap();

        let models_uri = Url::from_file_path(&models).unwrap();
        let main_uri = Url::from_file_path(&main).unwrap();

        let mut state = AnalysisState::new();
        assert!(state.did_open(&main_uri, main_src.to_string()).is_empty());

        // Hover on `current.name` shows struct field type.
        let field_off = main_src.find("current.name").unwrap() + "current.".len();
        let field_pos = crate::position::offset_to_position(main_src, field_off);
        let hover = state.hover(&main_uri, field_pos).expect("expected hover");
        let HoverContents::Markup(m) = hover.contents else { panic!("expected markdown") };
        assert!(m.value.contains("User.name: text"), "got: {}", m.value);

        // Hover on `users[0].name`.
        let list_field_off = main_src.find("users[0].name").unwrap() + "users[0].".len();
        let list_field_pos = crate::position::offset_to_position(main_src, list_field_off);
        let hover = state.hover(&main_uri, list_field_pos).expect("expected list field hover");
        let HoverContents::Markup(m) = hover.contents else { panic!("expected markdown") };
        assert!(m.value.contains("User.name: text"), "got: {}", m.value);

        // Go-to-definition from main.txr into imported models.txr.
        let def = state.goto_definition(&main_uri, field_pos).expect("expected definition");
        let GotoDefinitionResponse::Scalar(loc) = def else { panic!("expected scalar") };
        assert_eq!(loc.uri, models_uri);

        // Hover on local `count`, `for` var `i`, `catch` var `err`.
        let count_pos = crate::position::offset_to_position(main_src, main_src.find("count = 1").unwrap());
        let HoverContents::Markup(m) = state.hover(&main_uri, count_pos).unwrap().contents else { panic!() };
        assert!(m.value.contains("(local) num: count"), "got: {}", m.value);

        let for_pos = crate::position::offset_to_position(main_src, main_src.find("printLine(i)").unwrap() + "printLine(".len());
        let HoverContents::Markup(m) = state.hover(&main_uri, for_pos).unwrap().contents else { panic!() };
        assert!(m.value.contains("(for) num: i"), "got: {}", m.value);

        let catch_pos = crate::position::offset_to_position(main_src, main_src.find("printLine(err)").unwrap() + "printLine(".len());
        let HoverContents::Markup(m) = state.hover(&main_uri, catch_pos).unwrap().contents else { panic!() };
        assert!(m.value.contains("(catch) text: err"), "got: {}", m.value);

        // Completion after `:` for all 11 stdlib modules.
        for module in [
            "console", "list", "map", "math", "text", "json", "convert", "file", "time", "http",
            "dom",
        ] {
            let probe = format!("main(\n  {module}:\n)\n");
            state.did_change(&main_uri, probe.clone());
            let off = probe.find(':').unwrap() + 1;
            let pos = crate::position::offset_to_position(&probe, off);
            let Some(CompletionResponse::Array(items)) = state.completion(&main_uri, pos) else {
                panic!("expected completions for {module}:");
            };
            assert!(!items.is_empty(), "empty completions for {module}:");
            if module == "dom" {
                let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
                assert_eq!(labels.len(), 12, "expected 12 dom actions, got: {labels:?}");
                for expected in [
                    "setHtml",
                    "setText",
                    "appendHtml",
                    "appendCss",
                    "setCss",
                    "remove",
                    "value",
                    "setValue",
                    "addClass",
                    "removeClass",
                    "waitEvent",
                    "waitClick",
                ] {
                    assert!(labels.contains(&expected), "missing dom:{expected} in {labels:?}");
                }
            }
        }

        // Completion after `.` using last valid AST cache even when buffer has incomplete `current.`.
        state.did_change(&main_uri, main_src.to_string());
        let dot_probe = "import './models.txr'\nvars(\n  User: current\n)\nmain(\n  current.\n)\n";
        state.did_change(&main_uri, dot_probe.to_string());
        let dot_pos = crate::position::offset_to_position(dot_probe, dot_probe.find("current.").unwrap() + "current.".len());
        let Some(CompletionResponse::Array(items)) = state.completion(&main_uri, dot_pos) else {
            panic!("expected struct field completions");
        };
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"name") && labels.contains(&"age"), "got: {labels:?}");

        // Formatting returns empty vec on syntax error (never wipes buffer).
        assert!(state.format(&main_uri).is_empty());

        // Formatting returns full-document edit when unformatted.
        let unfmt = "vars(\nnum:   x,y\n)";
        state.did_change(&main_uri, unfmt.to_string());
        let edits = state.format(&main_uri);
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].new_text, "vars(\n  num: x, y\n)\n");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clears_error_in_imported_file_itself() {
        let dir = temp_dir("imported_err");
        let models = dir.join("models.txr");
        let main = dir.join("main.txr");

        fs::write(&models, "struct User(\n  text: name\n)\n").unwrap();
        let main_src = "import './models.txr'\nmain(\n  console:printLine('ok')\n)\n";
        fs::write(&main, main_src).unwrap();

        let models_uri = Url::from_file_path(&models).unwrap();
        let main_uri = Url::from_file_path(&main).unwrap();

        let mut state = AnalysisState::new();
        assert!(state.did_open(&main_uri, main_src.to_string()).is_empty());

        // Syntax error directly inside imported file.
        let bad = "struct User(\n  text: name\n";
        let diags = state.did_open(&models_uri, bad.to_string());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].uri, models_uri);
        assert!(!diags[0].diagnostics.is_empty());
        assert!(state.published_uris.contains(&models_uri));

        // Fix imported file -> must send empty diagnostics for models_uri and drop from published_uris.
        let good = "struct User(\n  text: name\n)\n";
        let cleared = state.did_change(&models_uri, good.to_string());
        assert_eq!(cleared.len(), 1);
        assert_eq!(cleared[0].uri, models_uri);
        assert!(cleared[0].diagnostics.is_empty());
        assert!(!state.published_uris.contains(&models_uri));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dom_hover_and_target_auto_detection() {
        let dir = temp_dir("dom_target");
        let app = dir.join("app.txr");
        let dom_src = "\
vars(
  text: chosen
)
main(
  dom:appendCss('.ok { color: green }')
  dom:setHtml('#root', '<button id=\"ok\">OK</button>')
  attribute:chosen = dom:waitClick(['#ok'])
  dom:setText('#root', 'clicked')
)
load:main()
";
        fs::write(&app, dom_src).unwrap();
        let app_uri = Url::from_file_path(&app).unwrap();

        let mut state = AnalysisState::new();
        let diags = state.did_open(&app_uri, dom_src.to_string());
        assert!(diags.is_empty(), "unexpected diagnostics for web dom app: {diags:?}");

        // Hover on `dom:waitClick`.
        let action_off = dom_src.find("waitClick").unwrap();
        let action_pos = crate::position::offset_to_position(dom_src, action_off);
        let HoverContents::Markup(m) = state.hover(&app_uri, action_pos).expect("dom hover").contents else {
            panic!("expected markdown hover");
        };
        assert!(m.value.contains("dom:waitClick(selectors: list<text>) -> text"), "got: {}", m.value);

        // Hover on module name `dom`.
        let mod_off = dom_src.find("dom:setText").unwrap();
        let mod_pos = crate::position::offset_to_position(dom_src, mod_off);
        let HoverContents::Markup(m) = state.hover(&app_uri, mod_pos).expect("dom module hover").contents else {
            panic!("expected markdown hover");
        };
        assert!(m.value.contains("`dom`"), "got: {}", m.value);

        // Target auto-detection checks.
        let (dom_prog, _) = load_program_with_overlays(&app.to_string_lossy(), &state.overlays).unwrap();
        assert_eq!(detect_analysis_target(&dom_prog), Target::Web);

        let mixed_file = dir.join("mixed_file.txr");
        let mixed_file_src = "main(\n  dom:remove('#x')\n  file:exists('a.txt')\n)\n";
        fs::write(&mixed_file, mixed_file_src).unwrap();
        let (mixed_prog, _) = load_program_with_overlays(&mixed_file.to_string_lossy(), &HashMap::new()).unwrap();
        assert_eq!(detect_analysis_target(&mixed_prog), Target::Node);

        let mixed_read = dir.join("mixed_read.txr");
        let mixed_read_src = "vars(\n  text: s\n)\nmain(\n  dom:remove('#x')\n  attribute:s = console:read('?')\n)\n";
        fs::write(&mixed_read, mixed_read_src).unwrap();
        let (mixed_read_prog, _) = load_program_with_overlays(&mixed_read.to_string_lossy(), &HashMap::new()).unwrap();
        assert_eq!(detect_analysis_target(&mixed_read_prog), Target::Node);

        let node_only = dir.join("node_only.txr");
        let node_only_src = "main(\n  console:printLine('hi')\n)\n";
        fs::write(&node_only, node_only_src).unwrap();
        let (node_prog, _) = load_program_with_overlays(&node_only.to_string_lossy(), &HashMap::new()).unwrap();
        assert_eq!(detect_analysis_target(&node_prog), Target::Node);

        let _ = fs::remove_dir_all(&dir);
    }
}
