pub mod dependency;
pub mod symbols;
pub mod type_checker;

use std::collections::{HashMap, HashSet};
use crate::parser::ast::{Program, VarType};
use symbols::{SemanticError, SymbolTable};

#[derive(Debug)]
pub struct SemanticContext {
    pub symbols: SymbolTable,
    pub let_deps: HashMap<String, HashSet<String>>,
    pub json_parse_types: HashMap<(usize, usize), VarType>,
}

pub fn analyze(program: &Program) -> Result<SemanticContext, Vec<SemanticError>> {
    analyze_for_target(program, crate::Target::Node)
}

pub fn analyze_for_target(
    program: &Program,
    target: crate::Target,
) -> Result<SemanticContext, Vec<SemanticError>> {
    let symbols = SymbolTable::build(program)?;
    let (let_deps, mut dep_errs) = dependency::check_let_cycles(program);
    let let_targets: HashSet<String> = let_deps.keys().cloned().collect();

    let mut errors = Vec::new();
    let json_parse_types =
        match type_checker::check_program_for_target(program, &symbols, &let_targets, target) {
            Ok(map) => map,
            Err(mut e) => {
                errors.append(&mut e);
                HashMap::new()
            }
        };
    errors.append(&mut dep_errs);

    if errors.is_empty() {
        Ok(SemanticContext {
            symbols,
            let_deps,
            json_parse_types,
        })
    } else {
        Err(errors)
    }
}
