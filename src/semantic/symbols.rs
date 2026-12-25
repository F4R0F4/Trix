use std::collections::HashMap;
use crate::lexer::Span;
use crate::parser::ast::{Program, TopLevelItem, VarType};

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticError {
    pub message: String,
    pub span: Span,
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

#[derive(Debug, Default)]
pub struct SymbolTable {
    pub vars: HashMap<String, VarInfo>,
    pub blocks: HashMap<String, Vec<VarType>>,
    pub functions: HashMap<String, FnSig>,
}

impl SymbolTable {
    pub fn build(program: &Program) -> Result<Self, Vec<SemanticError>> {
        let mut table = Self::default();
        let mut errors = Vec::new();

        for item in &program.items {
            match item {
                TopLevelItem::VarsBlock(decls) => {
                    for decl in decls {
                        for name in &decl.names {
                            if let Some(prev) = table.vars.get(name) {
                                errors.push(SemanticError {
                                    message: format!(
                                        "Variável '{}' já declarada anteriormente (span {:?})",
                                        name, prev.span
                                    ),
                                    span: decl.span,
                                });
                            } else if table.blocks.contains_key(name) {
                                errors.push(SemanticError {
                                    message: format!(
                                        "Variável '{}' colide com bloco de mesmo nome",
                                        name
                                    ),
                                    span: decl.span,
                                });
                            } else if table.functions.contains_key(name) {
                                errors.push(SemanticError {
                                    message: format!(
                                        "Variável '{}' colide com função 'fn' de mesmo nome",
                                        name
                                    ),
                                    span: decl.span,
                                });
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
                        errors.push(SemanticError {
                            message: format!("Bloco '{}' já declarado", block.name),
                            span: block.span,
                        });
                    } else if table.vars.contains_key(&block.name) {
                        errors.push(SemanticError {
                            message: format!(
                                "Bloco '{}' colide com variável global de mesmo nome",
                                block.name
                            ),
                            span: block.span,
                        });
                    } else if table.functions.contains_key(&block.name) {
                        errors.push(SemanticError {
                            message: format!(
                                "Bloco '{}' colide com função 'fn' de mesmo nome",
                                block.name
                            ),
                            span: block.span,
                        });
                    } else {
                        let param_types =
                            block.params.iter().map(|p| p.var_type.clone()).collect();
                        table.blocks.insert(block.name.clone(), param_types);
                    }
                }
                TopLevelItem::FnDef(f) => {
                    if table.functions.contains_key(&f.name) {
                        errors.push(SemanticError {
                            message: format!("Função '{}' já declarada", f.name),
                            span: f.span,
                        });
                    } else if table.vars.contains_key(&f.name) {
                        errors.push(SemanticError {
                            message: format!(
                                "Função '{}' colide com variável global de mesmo nome",
                                f.name
                            ),
                            span: f.span,
                        });
                    } else if table.blocks.contains_key(&f.name) {
                        errors.push(SemanticError {
                            message: format!(
                                "Função '{}' colide com bloco de mesmo nome",
                                f.name
                            ),
                            span: f.span,
                        });
                    } else {
                        let params = f.params.iter().map(|p| p.var_type.clone()).collect();
                        table.functions.insert(
                            f.name.clone(),
                            FnSig {
                                params,
                                return_type: f.return_type.clone(),
                            },
                        );
                    }
                }
                TopLevelItem::Stmt(_) => {}
            }
        }

        if errors.is_empty() {
            Ok(table)
        } else {
            Err(errors)
        }
    }
}
