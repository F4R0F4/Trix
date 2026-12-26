use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::diagnostics::{self, Diagnostic};
use crate::lexer::{Lexer, Span};
use crate::parser::ast::{Program, Stmt, TopLevelItem};
use crate::parser::parser::Parser;

#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: String,
    pub source: String,
    pub base_offset: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    pub files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, path: String, source: String) -> usize {
        // Gap de +1 byte garante que o EOF de um arquivo nunca colida com o byte 0 do próximo.
        let base_offset = self
            .files
            .last()
            .map(|f| f.base_offset + f.source.len() + 1)
            .unwrap_or(0);
        self.files.push(SourceFile {
            path,
            source,
            base_offset,
        });
        base_offset
    }

    fn find_entry(&self, span: Span) -> Option<&SourceFile> {
        self.files.iter().find(|entry| {
            entry.base_offset <= span.start && span.start <= entry.base_offset + entry.source.len()
        })
    }

    pub fn locate_span(&self, span: Span) -> Option<(&SourceFile, Span)> {
        let entry = self.find_entry(span)?;
        let local_span = Span {
            start: span.start.saturating_sub(entry.base_offset),
            end: span.end.saturating_sub(entry.base_offset),
        };
        Some((entry, local_span))
    }

    pub fn format_diagnostic(&self, kind: &str, span: Span, message: &str) -> String {
        if let Some((entry, local_span)) = self.locate_span(span) {
            diagnostics::format_diagnostic_in_file(
                kind,
                &entry.path,
                &entry.source,
                local_span,
                message,
            )
        } else {
            format!("{kind}: {message}")
        }
    }

    pub fn resolve_diagnostic(
        &self,
        code: &str,
        span: Span,
        message: &str,
        hint: Option<String>,
    ) -> Diagnostic {
        if let Some((entry, local_span)) = self.locate_span(span) {
            let (line, column) = diagnostics::span_to_line_col(&entry.source, local_span.start);
            Diagnostic {
                code: code.to_string(),
                file: entry.path.clone(),
                line,
                column,
                message: message.to_string(),
                hint,
            }
        } else {
            Diagnostic {
                code: code.to_string(),
                file: String::new(),
                line: 1,
                column: 1,
                message: message.to_string(),
                hint,
            }
        }
    }

    pub fn format_structured_diagnostic(
        &self,
        kind: &str,
        code: &str,
        span: Span,
        message: &str,
        hint: Option<&str>,
    ) -> String {
        if let Some((entry, local_span)) = self.locate_span(span) {
            diagnostics::format_structured_diagnostic(
                kind,
                code,
                Some(&entry.path),
                &entry.source,
                local_span,
                message,
                hint,
            )
        } else {
            match hint {
                Some(h) => format!("{kind} [{code}]: {message}\n  hint: {h}"),
                None => format!("{kind} [{code}]: {message}"),
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadError {
    pub message: String,
    pub diagnostics: Vec<Diagnostic>,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LoadError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting,
    Visited,
}

struct Loader<'a> {
    source_map: SourceMap,
    states: HashMap<PathBuf, VisitState>,
    stack: Vec<PathBuf>,
    merged_items: Vec<TopLevelItem>,
    entry_dir: PathBuf,
    overlays: &'a HashMap<PathBuf, String>,
}

impl<'a> Loader<'a> {
    fn new(entry_dir: PathBuf, overlays: &'a HashMap<PathBuf, String>) -> Self {
        Self {
            source_map: SourceMap::new(),
            states: HashMap::new(),
            stack: Vec::new(),
            merged_items: Vec::new(),
            entry_dir,
            overlays,
        }
    }

    fn display_for_cycle(&self, path: &Path) -> String {
        if let Ok(rel) = path.strip_prefix(&self.entry_dir) {
            rel.to_string_lossy().into_owned()
        } else {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned())
        }
    }

    fn read_source(&self, path: &Path) -> Result<String, LoadError> {
        if let Some(overlay) = lookup_overlay(path, self.overlays) {
            return Ok(overlay.clone());
        }
        fs::read_to_string(path).map_err(|e| {
            let file = path.to_string_lossy().into_owned();
            let raw_msg = format!("Erro ao ler '{file}': {e}");
            let hint =
                Some("Verifique permissões de leitura e se o arquivo é UTF-8 válido.".to_string());
            let diag = Diagnostic {
                code: "E020".to_string(),
                file: file.clone(),
                line: 1,
                column: 1,
                message: raw_msg.clone(),
                hint: hint.clone(),
            };
            LoadError {
                message: format!(
                    "Erro de leitura [E020] em {file}:1:1: {raw_msg}\n  hint: {}",
                    hint.as_deref().unwrap()
                ),
                diagnostics: vec![diag],
            }
        })
    }

    fn visit(&mut self, canon_path: PathBuf, is_entry: bool) -> Result<(), LoadError> {
        let source = self.read_source(&canon_path)?;

        let path_str = canon_path.to_string_lossy().into_owned();
        let base_offset = self.source_map.add_file(path_str, source);
        let source_ref = &self.source_map.files.last().unwrap().source;

        let tokens = Lexer::new_with_offset(source_ref, base_offset)
            .tokenize()
            .map_err(|err| {
                let diag = self.source_map.resolve_diagnostic(
                    err.code,
                    err.span,
                    &err.message,
                    err.hint.clone(),
                );
                let formatted = self.source_map.format_structured_diagnostic(
                    "Erro léxico",
                    err.code,
                    err.span,
                    &err.message,
                    err.hint.as_deref(),
                );
                LoadError {
                    message: formatted,
                    diagnostics: vec![diag],
                }
            })?;

        let program = Parser::new(tokens).parse_program().map_err(|err| {
            let diag = self.source_map.resolve_diagnostic(
                err.code,
                err.span,
                &err.message,
                err.hint.clone(),
            );
            let formatted = self.source_map.format_structured_diagnostic(
                "Erro sintático",
                err.code,
                err.span,
                &err.message,
                err.hint.as_deref(),
            );
            LoadError {
                message: formatted,
                diagnostics: vec![diag],
            }
        })?;

        self.states.insert(canon_path.clone(), VisitState::Visiting);
        self.stack.push(canon_path.clone());

        let parent_dir = canon_path.parent().unwrap_or_else(|| Path::new("."));
        let mut imports = Vec::new();
        let mut own_items = Vec::new();

        for item in program.items {
            match item {
                TopLevelItem::Import { path, span } => imports.push((path, span)),
                TopLevelItem::ExternBlock(ext) => own_items.push(TopLevelItem::ExternBlock(ext)),
                TopLevelItem::Stmt(stmt) => {
                    if !is_entry {
                        let span = stmt_span(&stmt);
                        let raw_msg = "Instruções de topo não são permitidas em arquivo importado; apenas o arquivo de entrada pode executá-las";
                        let hint = Some(
                            "Mova esta instrução para dentro de um bloco/fn ou para o arquivo de entrada principal."
                                .to_string(),
                        );
                        let diag =
                            self.source_map
                                .resolve_diagnostic("E022", span, raw_msg, hint.clone());
                        let formatted = self.source_map.format_structured_diagnostic(
                            "Erro de importação",
                            "E022",
                            span,
                            raw_msg,
                            hint.as_deref(),
                        );
                        return Err(LoadError {
                            message: formatted,
                            diagnostics: vec![diag],
                        });
                    }
                    own_items.push(TopLevelItem::Stmt(stmt));
                }
                other => own_items.push(other),
            }
        }

        for (import_path, span) in imports {
            let candidate = parent_dir.join(&import_path);
            let dep_canon = resolve_path(&candidate, self.overlays).map_err(|e| {
                let raw_msg = format!(
                    "Não foi possível localizar o arquivo importado '{import_path}': {e}"
                );
                let hint = Some(format!(
                    "Verifique se o caminho relativo '{import_path}' existe em relação ao arquivo atual."
                ));
                let diag =
                    self.source_map
                        .resolve_diagnostic("E020", span, &raw_msg, hint.clone());
                let formatted = self.source_map.format_structured_diagnostic(
                    "Erro de importação",
                    "E020",
                    span,
                    &raw_msg,
                    hint.as_deref(),
                );
                LoadError {
                    message: formatted,
                    diagnostics: vec![diag],
                }
            })?;

            match self.states.get(&dep_canon).copied() {
                Some(VisitState::Visited) => {
                    // Deduplicação (grafos em diamante / múltiplos imports).
                }
                Some(VisitState::Visiting) => {
                    let idx = self
                        .stack
                        .iter()
                        .position(|p| p == &dep_canon)
                        .unwrap_or(0);
                    let mut chain: Vec<String> = self.stack[idx..]
                        .iter()
                        .map(|p| self.display_for_cycle(p))
                        .collect();
                    chain.push(self.display_for_cycle(&dep_canon));
                    let raw_msg = format!("Ciclo de importação detectado: {}", chain.join(" -> "));
                    let hint = Some(
                        "Remova uma das dependências circulares ou extraia definições compartilhadas para um terceiro arquivo .txr."
                            .to_string(),
                    );
                    let diag =
                        self.source_map
                            .resolve_diagnostic("E021", span, &raw_msg, hint.clone());
                    let formatted = self.source_map.format_structured_diagnostic(
                        "Erro de importação",
                        "E021",
                        span,
                        &raw_msg,
                        hint.as_deref(),
                    );
                    return Err(LoadError {
                        message: formatted,
                        diagnostics: vec![diag],
                    });
                }
                None => {
                    self.visit(dep_canon, false)?;
                }
            }
        }

        self.stack.pop();
        self.states.insert(canon_path, VisitState::Visited);
        self.merged_items.extend(own_items);

        Ok(())
    }
}

fn normalize_path(path: &Path) -> PathBuf {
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

fn lookup_overlay<'a>(
    path: &Path,
    overlays: &'a HashMap<PathBuf, String>,
) -> Option<&'a String> {
    if overlays.is_empty() {
        return None;
    }
    if let Some(src) = overlays.get(path) {
        return Some(src);
    }
    let norm = normalize_path(path);
    if let Some(src) = overlays.get(&norm) {
        return Some(src);
    }
    let canon = fs::canonicalize(path).ok();
    if let Some(ref c) = canon {
        if let Some(src) = overlays.get(c) {
            return Some(src);
        }
    }
    for (k, v) in overlays {
        if normalize_path(k) == norm {
            return Some(v);
        }
        if let Some(ref c) = canon {
            if fs::canonicalize(k).ok().as_ref() == Some(c) {
                return Some(v);
            }
        }
    }
    None
}

fn resolve_path(
    candidate: &Path,
    overlays: &HashMap<PathBuf, String>,
) -> Result<PathBuf, std::io::Error> {
    match fs::canonicalize(candidate) {
        Ok(canon) => Ok(canon),
        Err(err) => {
            if lookup_overlay(candidate, overlays).is_some() {
                Ok(normalize_path(candidate))
            } else {
                Err(err)
            }
        }
    }
}

pub fn load_program_with_overlays(
    entry_path: &str,
    overlays: &HashMap<PathBuf, String>,
) -> Result<(Program, SourceMap), LoadError> {
    let canon_entry = resolve_path(Path::new(entry_path), overlays).map_err(|e| {
        let raw_msg = format!("Não foi possível localizar o arquivo '{entry_path}': {e}");
        let hint = Some("Verifique se o caminho do arquivo .txr está correto.".to_string());
        let diag = Diagnostic {
            code: "E020".to_string(),
            file: entry_path.to_string(),
            line: 1,
            column: 1,
            message: raw_msg.clone(),
            hint: hint.clone(),
        };
        LoadError {
            message: format!(
                "Erro de leitura [E020] em {entry_path}:1:1: {raw_msg}\n  hint: {}",
                hint.as_deref().unwrap()
            ),
            diagnostics: vec![diag],
        }
    })?;
    let entry_dir = canon_entry
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let mut loader = Loader::new(entry_dir, overlays);
    loader.visit(canon_entry, true)?;

    Ok((
        Program {
            items: loader.merged_items,
        },
        loader.source_map,
    ))
}

pub fn load_program(entry_path: &str) -> Result<(Program, SourceMap), LoadError> {
    load_program_with_overlays(entry_path, &HashMap::new())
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
