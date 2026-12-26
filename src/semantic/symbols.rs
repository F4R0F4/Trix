use std::collections::HashMap;
use crate::lexer::Span;
use crate::parser::ast::{Program, TopLevelItem, VarType};

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticError {
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub hint: Option<String>,
}

impl SemanticError {
    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            span,
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[derive(Debug, Clone)]
pub struct VarInfo {
    pub var_type: VarType,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnSig {
    pub params: Vec<VarType>,
    pub return_type: VarType,
}

#[derive(Debug, Clone)]
pub struct StructInfo {
    pub fields: Vec<(String, VarType)>,
    pub field_map: HashMap<String, VarType>,
    pub field_spans: HashMap<String, Span>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternFnInfo {
    pub is_async: bool,
    pub params: Vec<(String, VarType)>,
    pub return_type: Option<VarType>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ExternModuleInfo {
    pub specifier: String,
    pub alias: String,
    pub functions: HashMap<String, ExternFnInfo>,
    pub order: Vec<String>,
    pub span: Span,
}

pub const STDLIB_MODULES: &[&str] = &[
    "console", "list", "map", "math", "text", "json", "convert", "file", "time", "http", "dom",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Unvisited,
    Visiting,
    Visited,
}

#[derive(Debug, Default)]
pub struct SymbolTable {
    pub vars: HashMap<String, VarInfo>,
    pub blocks: HashMap<String, Vec<VarType>>,
    pub block_spans: HashMap<String, Span>,
    pub functions: HashMap<String, FnSig>,
    pub fn_spans: HashMap<String, Span>,
    pub structs: HashMap<String, StructInfo>,
    pub externs: HashMap<String, ExternModuleInfo>,
}

impl SymbolTable {
    pub fn build(program: &Program) -> Result<Self, Vec<SemanticError>> {
        let mut table = Self::default();
        let mut errors = Vec::new();

        for item in &program.items {
            match item {
                TopLevelItem::StructDef(s) => {
                    if table.structs.contains_key(&s.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            s.span,
                            format!("Struct '{}' já declarada", s.name),
                        ));
                    } else if table.vars.contains_key(&s.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            s.span,
                            format!(
                                "Struct '{}' colide com variável global de mesmo nome",
                                s.name
                            ),
                        ));
                    } else if table.blocks.contains_key(&s.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            s.span,
                            format!("Struct '{}' colide com bloco de mesmo nome", s.name),
                        ));
                    } else if table.functions.contains_key(&s.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            s.span,
                            format!(
                                "Struct '{}' colide com função 'fn' de mesmo nome",
                                s.name
                            ),
                        ));
                    } else {
                        let mut fields = Vec::new();
                        let mut field_map = HashMap::new();
                        let mut field_spans = HashMap::new();
                        for decl in &s.fields {
                            for field_name in &decl.names {
                                if field_map.contains_key(field_name) {
                                    errors.push(SemanticError::new(
                                        "E038",
                                        decl.span,
                                        format!(
                                            "Campo '{}' duplicado na struct '{}'",
                                            field_name, s.name
                                        ),
                                    ));
                                } else {
                                    fields.push((field_name.clone(), decl.var_type.clone()));
                                    field_map.insert(field_name.clone(), decl.var_type.clone());
                                    field_spans.insert(field_name.clone(), decl.span);
                                }
                            }
                        }
                        table.structs.insert(
                            s.name.clone(),
                            StructInfo {
                                fields,
                                field_map,
                                field_spans,
                                span: s.span,
                            },
                        );
                    }
                }
                TopLevelItem::VarsBlock(decls) => {
                    for decl in decls {
                        for name in &decl.names {
                            if let Some(prev) = table.vars.get(name) {
                                errors.push(SemanticError::new(
                                    "E030",
                                    decl.span,
                                    format!(
                                        "Variável '{}' já declarada anteriormente (span {:?})",
                                        name, prev.span
                                    ),
                                ));
                            } else if table.blocks.contains_key(name) {
                                errors.push(SemanticError::new(
                                    "E030",
                                    decl.span,
                                    format!("Variável '{}' colide com bloco de mesmo nome", name),
                                ));
                            } else if table.functions.contains_key(name) {
                                errors.push(SemanticError::new(
                                    "E030",
                                    decl.span,
                                    format!(
                                        "Variável '{}' colide com função 'fn' de mesmo nome",
                                        name
                                    ),
                                ));
                            } else if table.structs.contains_key(name) {
                                errors.push(SemanticError::new(
                                    "E030",
                                    decl.span,
                                    format!("Variável '{}' colide com struct de mesmo nome", name),
                                ));
                            } else {
                                table.vars.insert(
                                    name.clone(),
                                    VarInfo {
                                        var_type: decl.var_type.clone(),
                                        span: decl.span,
                                    },
                                );
                            }
                        }
                    }
                }
                TopLevelItem::Block(block) => {
                    if table.blocks.contains_key(&block.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            block.span,
                            format!("Bloco '{}' já declarado", block.name),
                        ));
                    } else if table.vars.contains_key(&block.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            block.span,
                            format!(
                                "Bloco '{}' colide com variável global de mesmo nome",
                                block.name
                            ),
                        ));
                    } else if table.functions.contains_key(&block.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            block.span,
                            format!(
                                "Bloco '{}' colide com função 'fn' de mesmo nome",
                                block.name
                            ),
                        ));
                    } else if table.structs.contains_key(&block.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            block.span,
                            format!("Bloco '{}' colide com struct de mesmo nome", block.name),
                        ));
                    } else {
                        let param_types =
                            block.params.iter().map(|p| p.var_type.clone()).collect();
                        table.blocks.insert(block.name.clone(), param_types);
                        table.block_spans.insert(block.name.clone(), block.span);
                    }
                }
                TopLevelItem::FnDef(f) => {
                    if table.functions.contains_key(&f.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            f.span,
                            format!("Função '{}' já declarada", f.name),
                        ));
                    } else if table.vars.contains_key(&f.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            f.span,
                            format!(
                                "Função '{}' colide com variável global de mesmo nome",
                                f.name
                            ),
                        ));
                    } else if table.blocks.contains_key(&f.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            f.span,
                            format!("Função '{}' colide com bloco de mesmo nome", f.name),
                        ));
                    } else if table.structs.contains_key(&f.name) {
                        errors.push(SemanticError::new(
                            "E030",
                            f.span,
                            format!("Função '{}' colide com struct de mesmo nome", f.name),
                        ));
                    } else {
                        let params = f.params.iter().map(|p| p.var_type.clone()).collect();
                        table.functions.insert(
                            f.name.clone(),
                            FnSig {
                                params,
                                return_type: f.return_type.clone(),
                            },
                        );
                        table.fn_spans.insert(f.name.clone(), f.span);
                    }
                }
                TopLevelItem::ExternBlock(ext) => {
                    if STDLIB_MODULES.contains(&ext.alias.as_str()) {
                        errors.push(
                            SemanticError::new(
                                "E030",
                                ext.span,
                                format!(
                                    "Alias de 'extern' '{}' colide com módulo nativo da stdlib",
                                    ext.alias
                                ),
                            )
                            .with_hint(
                                "Escolha outro alias após 'as' que não seja um módulo da stdlib (console, list, map, math, text, json, convert, file, time, http, dom).",
                            ),
                        );
                    } else if table.externs.contains_key(&ext.alias) {
                        errors.push(SemanticError::new(
                            "E030",
                            ext.span,
                            format!("Módulo extern '{}' já declarado", ext.alias),
                        ));
                    } else {
                        let mut functions = HashMap::new();
                        let mut order = Vec::new();
                        for f in &ext.items {
                            if functions.contains_key(&f.name) {
                                errors.push(SemanticError::new(
                                    "E030",
                                    f.span,
                                    format!(
                                        "Função '{}' duplicada no bloco extern '{}'",
                                        f.name, ext.alias
                                    ),
                                ));
                            } else {
                                let mut seen_params = std::collections::HashSet::new();
                                for p in &f.params {
                                    if !seen_params.insert(p.name.as_str()) {
                                        errors.push(SemanticError::new(
                                            "E030",
                                            p.span,
                                            format!(
                                                "Parâmetro '{}' duplicado na função extern '{}:{}'",
                                                p.name, ext.alias, f.name
                                            ),
                                        ));
                                    }
                                }
                                let params = f
                                    .params
                                    .iter()
                                    .map(|p| (p.name.clone(), p.var_type.clone()))
                                    .collect();
                                functions.insert(
                                    f.name.clone(),
                                    ExternFnInfo {
                                        is_async: f.is_async,
                                        params,
                                        return_type: f.return_type.clone(),
                                        span: f.span,
                                    },
                                );
                                order.push(f.name.clone());
                            }
                        }
                        table.externs.insert(
                            ext.alias.clone(),
                            ExternModuleInfo {
                                specifier: ext.specifier.clone(),
                                alias: ext.alias.clone(),
                                functions,
                                order,
                                span: ext.span,
                            },
                        );
                    }
                }
                TopLevelItem::Stmt(_) | TopLevelItem::Import { .. } => {}
            }
        }

        // Valida que todo VarType::Struct(name) referenciado em declarações de topo existe
        for item in &program.items {
            match item {
                TopLevelItem::StructDef(s) => {
                    for decl in &s.fields {
                        validate_type_exists(&decl.var_type, decl.span, &table.structs, &mut errors);
                    }
                }
                TopLevelItem::VarsBlock(decls) => {
                    for decl in decls {
                        validate_type_exists(&decl.var_type, decl.span, &table.structs, &mut errors);
                    }
                }
                TopLevelItem::Block(block) => {
                    for p in &block.params {
                        validate_type_exists(&p.var_type, p.span, &table.structs, &mut errors);
                    }
                }
                TopLevelItem::FnDef(f) => {
                    for p in &f.params {
                        validate_type_exists(&p.var_type, p.span, &table.structs, &mut errors);
                    }
                    validate_type_exists(&f.return_type, f.span, &table.structs, &mut errors);
                }
                TopLevelItem::ExternBlock(ext) => {
                    for f in &ext.items {
                        for p in &f.params {
                            validate_type_exists(&p.var_type, p.span, &table.structs, &mut errors);
                        }
                        if let Some(ret) = &f.return_type {
                            validate_type_exists(ret, f.span, &table.structs, &mut errors);
                        }
                    }
                }
                TopLevelItem::Stmt(_) | TopLevelItem::Import { .. } => {}
            }
        }

        check_struct_cycles(&table.structs, &mut errors);

        if errors.is_empty() {
            Ok(table)
        } else {
            Err(errors)
        }
    }
}

pub const MAP_KEY_HINT: &str =
    "Chaves de map<K, V> devem ser tipos primitivos (text, num, char ou bool) para evitar comparação por referência.";

pub fn is_primitive_map_key(ty: &VarType) -> bool {
    matches!(ty, VarType::Num | VarType::Text | VarType::Char | VarType::Bool)
}

fn validate_type_exists(
    ty: &VarType,
    span: Span,
    structs: &HashMap<String, StructInfo>,
    errors: &mut Vec<SemanticError>,
) {
    match ty {
        VarType::Struct(name) => {
            if !structs.contains_key(name) {
                errors.push(SemanticError::new(
                    "E030",
                    span,
                    format!("Struct '{}' não declarada", name),
                ));
            }
        }
        VarType::List(inner) => validate_type_exists(inner, span, structs, errors),
        VarType::Map(key, val) => {
            if !is_primitive_map_key(key) {
                errors.push(
                    SemanticError::new(
                        "E031",
                        span,
                        format!("Chave de map<K, V> deve ser tipo primitivo, recebido {:?}", key),
                    )
                    .with_hint(MAP_KEY_HINT),
                );
            }
            validate_type_exists(val, span, structs, errors);
        }
        VarType::Num | VarType::Text | VarType::Char | VarType::Bool => {}
    }
}

fn check_struct_cycles(structs: &HashMap<String, StructInfo>, errors: &mut Vec<SemanticError>) {
    let mut state: HashMap<String, VisitState> = structs
        .keys()
        .map(|k| (k.clone(), VisitState::Unvisited))
        .collect();
    let mut names: Vec<String> = structs.keys().cloned().collect();
    names.sort();

    for name in names {
        if state.get(&name).copied() == Some(VisitState::Unvisited) {
            dfs_struct(&name, structs, &mut state, &mut Vec::new(), errors);
        }
    }
}

fn collect_struct_deps(ty: &VarType, out: &mut Vec<String>) {
    match ty {
        VarType::Struct(name) => out.push(name.clone()),
        VarType::List(inner) => collect_struct_deps(inner, out),
        VarType::Map(key, val) => {
            collect_struct_deps(key, out);
            collect_struct_deps(val, out);
        }
        VarType::Num | VarType::Text | VarType::Char | VarType::Bool => {}
    }
}

fn dfs_struct(
    node: &str,
    structs: &HashMap<String, StructInfo>,
    state: &mut HashMap<String, VisitState>,
    stack: &mut Vec<String>,
    errors: &mut Vec<SemanticError>,
) {
    state.insert(node.to_string(), VisitState::Visiting);
    stack.push(node.to_string());

    if let Some(info) = structs.get(node) {
        for (_, field_ty) in &info.fields {
            let mut deps = Vec::new();
            collect_struct_deps(field_ty, &mut deps);
            for next in deps {
                if !structs.contains_key(&next) {
                    continue;
                }
                match state.get(&next).copied().unwrap_or(VisitState::Unvisited) {
                    VisitState::Unvisited => dfs_struct(&next, structs, state, stack, errors),
                    VisitState::Visiting => {
                        let cycle_start = stack.iter().position(|s| s == &next).unwrap_or(0);
                        let mut cycle = stack[cycle_start..].to_vec();
                        cycle.push(next.clone());
                        errors.push(
                            SemanticError::new(
                                "E035",
                                info.span,
                                format!(
                                    "Ciclo detectado em definições de 'struct': {}",
                                    cycle.join(" -> ")
                                ),
                            )
                            .with_hint(
                                "Remova a referência circular direta entre structs para garantir valores padrão finitos.",
                            ),
                        );
                    }
                    VisitState::Visited => {}
                }
            }
        }
    }

    stack.pop();
    state.insert(node.to_string(), VisitState::Visited);
}
