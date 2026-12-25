use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics;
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

    pub fn format_diagnostic(&self, kind: &str, span: Span, message: &str) -> String {
        if let Some(entry) = self.files.iter().find(|entry| {
            entry.base_offset <= span.start && span.start <= entry.base_offset + entry.source.len()
        }) {
            let local_span = Span {
                start: span.start.saturating_sub(entry.base_offset),
                end: span.end.saturating_sub(entry.base_offset),
            };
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
}

#[derive(Debug, Clone)]
pub struct LoadError {
    pub message: String,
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

struct Loader {
    source_map: SourceMap,
    states: HashMap<PathBuf, VisitState>,
    stack: Vec<PathBuf>,
    merged_items: Vec<TopLevelItem>,
    entry_dir: PathBuf,
}

impl Loader {
    fn new(entry_dir: PathBuf) -> Self {
        Self {
            source_map: SourceMap::new(),
            states: HashMap::new(),
            stack: Vec::new(),
            merged_items: Vec::new(),
            entry_dir,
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

    fn visit(&mut self, canon_path: PathBuf, is_entry: bool) -> Result<(), LoadError> {
        let source = fs::read_to_string(&canon_path).map_err(|e| LoadError {
            message: format!(
                "Erro ao ler '{}': {e}",
                canon_path.to_string_lossy()
            ),
        })?;

        let path_str = canon_path.to_string_lossy().into_owned();
        let base_offset = self.source_map.add_file(path_str, source);
        let source_ref = &self.source_map.files.last().unwrap().source;

        let tokens = Lexer::new_with_offset(source_ref, base_offset)
            .tokenize()
            .map_err(|err| LoadError {
                message: self
                    .source_map
                    .format_diagnostic("Erro léxico", err.span, &err.message),
            })?;

        let program = Parser::new(tokens)
            .parse_program()
            .map_err(|err| LoadError {
                message: self
                    .source_map
                    .format_diagnostic("Erro sintático", err.span, &err.message),
            })?;

        self.states.insert(canon_path.clone(), VisitState::Visiting);
        self.stack.push(canon_path.clone());

        let parent_dir = canon_path.parent().unwrap_or_else(|| Path::new("."));
        let mut imports = Vec::new();
        let mut own_items = Vec::new();

        for item in program.items {
            match item {
                TopLevelItem::Import { path, span } => imports.push((path, span)),
                TopLevelItem::Stmt(stmt) => {
                    if !is_entry {
                        let span = stmt_span(&stmt);
                        return Err(LoadError {
                            message: self.source_map.format_diagnostic(
                                "Erro de importação",
                                span,
                                "Instruções de topo não são permitidas em arquivo importado; apenas o arquivo de entrada pode executá-las",
                            ),
                        });
                    }
                    own_items.push(TopLevelItem::Stmt(stmt));
                }
                other => own_items.push(other),
            }
        }

        for (import_path, span) in imports {
            let candidate = parent_dir.join(&import_path);
            let dep_canon = fs::canonicalize(&candidate).map_err(|e| LoadError {
                message: self.source_map.format_diagnostic(
                    "Erro de importação",
                    span,
                    &format!(
                        "Não foi possível localizar o arquivo importado '{import_path}': {e}"
                    ),
                ),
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
                    return Err(LoadError {
                        message: self.source_map.format_diagnostic(
                            "Erro de importação",
                            span,
                            &format!("Ciclo de importação detectado: {}", chain.join(" -> ")),
                        ),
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

pub fn load_program(entry_path: &str) -> Result<(Program, SourceMap), LoadError> {
    let canon_entry = fs::canonicalize(entry_path).map_err(|e| LoadError {
        message: format!("Não foi possível localizar o arquivo '{entry_path}': {e}"),
    })?;
    let entry_dir = canon_entry
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let mut loader = Loader::new(entry_dir);
    loader.visit(canon_entry, true)?;

    Ok((
        Program {
            items: loader.merged_items,
        },
        loader.source_map,
    ))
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
