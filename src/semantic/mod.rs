pub mod dependency;
pub mod symbols;
pub mod type_checker;

use std::collections::{HashMap, HashSet};
use crate::parser::ast::Program;
use symbols::{SemanticError, SymbolTable};

#[derive(Debug)]
pub struct SemanticContext {
    pub symbols: SymbolTable,
    pub let_deps: HashMap<String, HashSet<String>>,
}

pub fn analyze(program: &Program) -> Result<SemanticContext, Vec<SemanticError>> {
    let symbols = SymbolTable::build(program)?;
    let (let_deps, mut dep_errs) = dependency::check_let_cycles(program);
    let let_targets: HashSet<String> = let_deps.keys().cloned().collect();

    let mut errors = Vec::new();
    if let Err(mut e) = type_checker::check_program(program, &symbols, &let_targets) {
        errors.append(&mut e);
    }
    errors.append(&mut dep_errs);

    if errors.is_empty() {
        Ok(SemanticContext { symbols, let_deps })
    } else {
        Err(errors)
    }
}
