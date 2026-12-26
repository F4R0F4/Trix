//! Fixed-point eligibility analysis and WebAssembly v1 code generation for Trix `fn` items.

use std::collections::{HashMap, HashSet};
use trix::parser::ast::*;
use trix::semantic::SemanticContext;

use crate::encoder::{
    encode_base64, encode_f64, encode_sleb128, encode_uleb128, op, FuncType, ModuleBuilder,
    ValType, BLOCK_VOID,
};

#[derive(Debug, Clone)]
pub struct WasmArtifact {
    pub bytes: Vec<u8>,
    pub base64: String,
    /// Map of accelerated `fn_name -> returns_bool`.
    pub functions: HashMap<String, bool>,
}

pub fn compile_program(program: &Program, _ctx: &SemanticContext) -> Result<Option<WasmArtifact>, String> {
    let mut all_fns: Vec<&FnDef> = Vec::new();
    for item in &program.items {
        if let TopLevelItem::FnDef(f) = item {
            all_fns.push(f);
        }
    }

    if all_fns.is_empty() {
        return Ok(None);
    }

    // Fixed-point eligibility analysis
    let mut eligible: HashSet<String> = all_fns
        .iter()
        .filter(|f| {
            var_type_to_val(&f.return_type).is_some()
                && f.params.iter().all(|p| var_type_to_val(&p.var_type).is_some())
        })
        .map(|f| f.name.clone())
        .collect();

    loop {
        let mut to_remove = Vec::new();
        for f in &all_fns {
            if !eligible.contains(&f.name) {
                continue;
            }
            let mut env: HashMap<String, ValType> = HashMap::new();
            for p in &f.params {
                if let Some(vt) = var_type_to_val(&p.var_type) {
                    env.insert(p.name.clone(), vt);
                }
            }
            if !check_stmts_eligible(&f.body, &mut env, &eligible) {
                to_remove.push(f.name.clone());
            }
        }
        if to_remove.is_empty() {
            break;
        }
        for name in to_remove {
            eligible.remove(&name);
        }
    }

    let eligible_fns: Vec<&FnDef> = all_fns
        .into_iter()
        .filter(|f| eligible.contains(&f.name))
        .collect();

    if eligible_fns.is_empty() {
        return Ok(None);
    }

    let mut module = ModuleBuilder::new();
    let mut fn_indices: HashMap<String, u32> = HashMap::new();
    let mut functions_map: HashMap<String, bool> = HashMap::new();

    for f in &eligible_fns {
        let params: Vec<ValType> = f
            .params
            .iter()
            .map(|p| var_type_to_val(&p.var_type).expect("checked eligible"))
            .collect();
        let ret = var_type_to_val(&f.return_type).expect("checked eligible");
        let type_idx = module.add_type(FuncType {
            params,
            results: vec![ret],
        });
        let func_idx = module.add_function(type_idx);
        module.add_export_func(f.name.clone(), func_idx);
        fn_indices.insert(f.name.clone(), func_idx);
        functions_map.insert(f.name.clone(), ret == ValType::I32);
    }

    // Build lookup of return types for eligible functions
    let fn_returns: HashMap<String, ValType> = eligible_fns
        .iter()
        .map(|f| {
            (
                f.name.clone(),
                var_type_to_val(&f.return_type).expect("checked eligible"),
            )
        })
        .collect();

    for f in &eligible_fns {
        let mut fc = FnCompiler::new(f, &fn_indices, &fn_returns);
        fc.compile_body(&f.body)?;
        let (locals, code) = fc.finish();
        module.add_code(locals, code);
    }

    let bytes = module.finish();
    let base64 = encode_base64(&bytes);
    Ok(Some(WasmArtifact {
        bytes,
        base64,
        functions: functions_map,
    }))
}

fn var_type_to_val(ty: &VarType) -> Option<ValType> {
    match ty {
        VarType::Num => Some(ValType::F64),
        VarType::Bool => Some(ValType::I32),
        _ => None,
    }
}

fn check_stmts_eligible(
    stmts: &[Stmt],
    env: &mut HashMap<String, ValType>,
    eligible: &HashSet<String>,
) -> bool {
    for stmt in stmts {
        if !check_stmt_eligible(stmt, env, eligible) {
            return false;
        }
    }
    true
}

fn check_stmt_eligible(
    stmt: &Stmt,
    env: &mut HashMap<String, ValType>,
    eligible: &HashSet<String>,
) -> bool {
    match stmt {
        Stmt::LocalVars { decls, .. } => {
            for decl in decls {
                let Some(vt) = var_type_to_val(&decl.var_type) else {
                    return false;
                };
                for name in &decl.names {
                    env.insert(name.clone(), vt);
                }
            }
            true
        }
        Stmt::Attribute { target, value, .. } => {
            env.contains_key(target) && check_expr_eligible(value, env, eligible)
        }
        Stmt::Return { value, .. } => check_expr_eligible(value, env, eligible),
        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            if !check_cond_eligible(condition, env, eligible) {
                return false;
            }
            if !check_stmts_eligible(then_body, env, eligible) {
                return false;
            }
            if let Some(eb) = else_body {
                if !check_stmts_eligible(eb, env, eligible) {
                    return false;
                }
            }
            true
        }
        Stmt::While {
            condition, body, ..
        } => {
            check_cond_eligible(condition, env, eligible)
                && check_stmts_eligible(body, env, eligible)
        }
        Stmt::For {
            var,
            source: ForSource::Range { start, end },
            body,
            ..
        } => {
            if !check_expr_eligible(start, env, eligible)
                || !check_expr_eligible(end, env, eligible)
            {
                return false;
            }
            let prev = env.insert(var.clone(), ValType::F64);
            let ok = check_stmts_eligible(body, env, eligible);
            match prev {
                Some(old) => {
                    env.insert(var.clone(), old);
                }
                None => {
                    env.remove(var);
                }
            }
            ok
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => true,
        Stmt::Pipe { steps, .. } => check_stmts_eligible(steps, env, eligible),
        // Unsupported statements fall back to JS
        Stmt::For {
            source: ForSource::Iterable(_),
            ..
        }
        | Stmt::AttributeIndex { .. }
        | Stmt::AttributePath { .. }
        | Stmt::LetFormula { .. }
        | Stmt::Load { .. }
        | Stmt::Kill { .. }
        | Stmt::Call { .. }
        | Stmt::TryCatch { .. }
        | Stmt::Throw { .. } => false,
    }
}

fn check_cond_eligible(
    cond: &Condition,
    env: &HashMap<String, ValType>,
    eligible: &HashSet<String>,
) -> bool {
    match cond {
        Condition::Expr(e) => check_expr_eligible(e, env, eligible),
        Condition::Distributed {
            left, right, value, ..
        } => {
            env.contains_key(left)
                && env.contains_key(right)
                && check_expr_eligible(value, env, eligible)
        }
    }
}

fn check_expr_eligible(
    expr: &Expr,
    env: &HashMap<String, ValType>,
    eligible: &HashSet<String>,
) -> bool {
    match &expr.kind {
        ExprKind::Number(_) | ExprKind::Bool(_) => true,
        ExprKind::Ident(name) => env.contains_key(name),
        ExprKind::Unary { op, expr } => {
            matches!(op, UnaryOp::Neg | UnaryOp::Not) && check_expr_eligible(expr, env, eligible)
        }
        ExprKind::Binary { left, op, right } => {
            matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Mod
                    | BinOp::EqEq
                    | BinOp::NotEq
                    | BinOp::Lt
                    | BinOp::LtEq
                    | BinOp::Gt
                    | BinOp::GtEq
                    | BinOp::Or
                    | BinOp::And
            ) && check_expr_eligible(left, env, eligible)
                && check_expr_eligible(right, env, eligible)
        }
        ExprKind::FnCall { name, args } => {
            eligible.contains(name) && args.iter().all(|a| check_expr_eligible(a, env, eligible))
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            if module != "math" {
                return false;
            }
            let expected_arity = match action.as_str() {
                "sqrt" | "abs" | "floor" | "ceil" => 1,
                "min" | "max" => 2,
                _ => return false,
            };
            if args.len() != expected_arity {
                return false;
            }
            args.iter().all(|arg| match arg {
                CallArg::Expr(e) => check_expr_eligible(e, env, eligible),
                CallArg::Interpolated(_) => false,
            })
        }
        // Unsupported expressions fall back to JS
        ExprKind::StringLit(_)
        | ExprKind::ListLit(_)
        | ExprKind::MapLit(_)
        | ExprKind::Index { .. }
        | ExprKind::StructLit { .. }
        | ExprKind::FieldAccess { .. } => false,
    }
}

#[derive(Debug, Clone, Copy)]
struct LoopTargets {
    break_depth: u32,
    continue_depth: u32,
}

fn is_neg_zero(x: f64) -> bool {
    x == 0.0 && x.is_sign_negative()
}

fn is_foldable_num(x: f64) -> bool {
    x.is_finite() && !is_neg_zero(x)
}

/// Safely folds constant numeric expressions only when every evaluated operand
/// and the final result are finite and not `-0.0`.
fn eval_const_num(expr: &Expr) -> Option<f64> {
    let val = match &expr.kind {
        ExprKind::Number(n) => *n,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => -eval_const_num(inner)?,
        ExprKind::Binary { left, op, right } => {
            let l = eval_const_num(left)?;
            let r = eval_const_num(right)?;
            match op {
                BinOp::Add => l + r,
                BinOp::Sub => l - r,
                BinOp::Mul => l * r,
                BinOp::Div => l / r,
                BinOp::Mod => l % r,
                _ => return None,
            }
        }
        _ => return None,
    };
    if is_foldable_num(val) {
        Some(val)
    } else {
        None
    }
}

fn is_const_zero(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Number(n) => *n == 0.0,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => is_const_zero(inner),
        _ => eval_const_num(expr) == Some(0.0),
    }
}

/// Returns `Some(1.0 / b)` when `b` is a finite non-zero exact power of 2 in
/// `[1e-300, 1e300]` whose reciprocal is normal and exact in IEEE 754 `f64`.
fn exact_pow2_reciprocal(b: f64) -> Option<f64> {
    let abs_b = b.abs();
    if b.is_finite()
        && b != 0.0
        && (1e-300..=1e300).contains(&abs_b)
        && abs_b.is_normal()
        && abs_b.log2().fract() == 0.0
        && (abs_b.to_bits() & 0x000F_FFFF_FFFF_FFFF) == 0
    {
        let recip = 1.0 / b;
        if recip.is_finite() && recip.is_normal() && recip * b == 1.0 {
            return Some(recip);
        }
    }
    None
}

fn as_exact_u32(n: f64) -> Option<u32> {
    if n.is_finite() && n.fract() == 0.0 && n >= 0.0 && n <= u32::MAX as f64 {
        Some(n as u32)
    } else {
        None
    }
}

fn collect_assigned_vars(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::LocalVars { decls, .. } => {
                for decl in decls {
                    for name in &decl.names {
                        out.insert(name.clone());
                    }
                }
            }
            Stmt::Attribute { target, .. } => {
                out.insert(target.clone());
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_assigned_vars(then_body, out);
                if let Some(eb) = else_body {
                    collect_assigned_vars(eb, out);
                }
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                collect_assigned_vars(body, out);
            }
            Stmt::Pipe { steps, .. } => {
                collect_assigned_vars(steps, out);
            }
            _ => {}
        }
    }
}

struct FnCompiler<'a> {
    fn_indices: &'a HashMap<String, u32>,
    fn_returns: &'a HashMap<String, ValType>,
    /// Declared (non-parameter) local types in index order.
    declared_locals: Vec<ValType>,
    param_count: u32,
    /// Active name -> (local_idx, val_type).
    locals: HashMap<String, (u32, ValType)>,
    /// Statically proven inclusive `u32` ranges `[min, max]` for local variables.
    u32_ranges: HashMap<String, (u32, u32)>,
    code: Vec<u8>,
    control_depth: u32,
    loop_stack: Vec<LoopTargets>,
    /// Lazily allocated scratch locals for `%` (JS remainder).
    rem_scratch: Option<(u32, u32, u32)>,
}

impl<'a> FnCompiler<'a> {
    fn new(
        func: &FnDef,
        fn_indices: &'a HashMap<String, u32>,
        fn_returns: &'a HashMap<String, ValType>,
    ) -> Self {
        let mut locals = HashMap::new();
        for (i, p) in func.params.iter().enumerate() {
            let vt = var_type_to_val(&p.var_type).expect("checked eligible");
            locals.insert(p.name.clone(), (i as u32, vt));
        }
        Self {
            fn_indices,
            fn_returns,
            declared_locals: Vec::new(),
            param_count: func.params.len() as u32,
            locals,
            u32_ranges: HashMap::new(),
            code: Vec::new(),
            control_depth: 0,
            loop_stack: Vec::new(),
            rem_scratch: None,
        }
    }

    fn infer_u32_range(&self, expr: &Expr) -> Option<(u32, u32)> {
        if let Some(n) = eval_const_num(expr) {
            return as_exact_u32(n).map(|u| (u, u));
        }
        match &expr.kind {
            ExprKind::Ident(name) => self.u32_ranges.get(name).copied(),
            ExprKind::Binary {
                left,
                op: BinOp::Mod,
                right,
            } => {
                let (_, l_max) = self.infer_u32_range(left)?;
                let (r_min, r_max) = self.infer_u32_range(right)?;
                if r_min >= 1 {
                    Some((0, (r_max - 1).min(l_max)))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn can_use_u32_rem(&self, left: &Expr, right: &Expr) -> bool {
        let Some(_) = self.infer_u32_range(left) else {
            return false;
        };
        matches!(self.infer_u32_range(right), Some((r_min, _)) if r_min >= 1)
    }

    fn emit_u32_operand(&mut self, expr: &Expr) -> Result<(), String> {
        if let Some(n) = eval_const_num(expr) {
            if let Some(u) = as_exact_u32(n) {
                self.code.push(op::I32_CONST);
                encode_sleb128(u as i32, &mut self.code);
                return Ok(());
            }
        }
        self.emit_expr(expr)?;
        self.code.push(op::I32_TRUNC_F64_U);
        Ok(())
    }

    fn alloc_local(&mut self, vt: ValType) -> u32 {
        let idx = self.param_count + self.declared_locals.len() as u32;
        self.declared_locals.push(vt);
        idx
    }

    fn get_rem_scratch(&mut self) -> (u32, u32, u32) {
        if let Some(s) = self.rem_scratch {
            return s;
        }
        let a = self.alloc_local(ValType::F64);
        let b = self.alloc_local(ValType::F64);
        let r = self.alloc_local(ValType::F64);
        self.rem_scratch = Some((a, b, r));
        (a, b, r)
    }

    fn compile_body(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        self.emit_stmts(stmts)?;
        // Guarantee Wasm stack validation at function exit (Trix checks definite return).
        self.code.push(op::UNREACHABLE);
        self.code.push(op::END);
        Ok(())
    }

    fn finish(self) -> (Vec<(u32, ValType)>, Vec<u8>) {
        let mut rle: Vec<(u32, ValType)> = Vec::new();
        for vt in self.declared_locals {
            if let Some((count, last_vt)) = rle.last_mut() {
                if *last_vt == vt {
                    *count += 1;
                    continue;
                }
            }
            rle.push((1, vt));
        }
        (rle, self.code)
    }

    fn emit_stmts(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        for stmt in stmts {
            self.emit_stmt(stmt)?;
        }
        Ok(())
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match stmt {
            Stmt::LocalVars { decls, .. } => {
                for decl in decls {
                    let vt = var_type_to_val(&decl.var_type)
                        .ok_or_else(|| "tipo local não suportado em Wasm".to_string())?;
                    for name in &decl.names {
                        let idx = self.alloc_local(vt);
                        self.locals.insert(name.clone(), (idx, vt));
                        self.u32_ranges.remove(name);
                    }
                }
                Ok(())
            }
            Stmt::Attribute { target, value, .. } => {
                let (idx, _) = *self
                    .locals
                    .get(target)
                    .ok_or_else(|| format!("variável local '{target}' não encontrada"))?;
                self.emit_expr(value)?;
                match self.infer_u32_range(value) {
                    Some(range) => {
                        self.u32_ranges.insert(target.clone(), range);
                    }
                    None => {
                        self.u32_ranges.remove(target);
                    }
                }
                self.code.push(op::LOCAL_SET);
                encode_uleb128(idx, &mut self.code);
                Ok(())
            }
            Stmt::Return { value, .. } => {
                self.emit_expr(value)?;
                self.code.push(op::RETURN);
                Ok(())
            }
            Stmt::Pipe { steps, .. } => self.emit_stmts(steps),
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                self.emit_condition(condition)?;
                let before_ranges = self.u32_ranges.clone();
                let mut mutated = HashSet::new();
                collect_assigned_vars(then_body, &mut mutated);
                if let Some(eb) = else_body {
                    collect_assigned_vars(eb, &mut mutated);
                }

                self.code.push(op::IF);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                self.emit_stmts(then_body)?;
                if let Some(eb) = else_body {
                    self.u32_ranges = before_ranges.clone();
                    self.code.push(op::ELSE);
                    self.emit_stmts(eb)?;
                }
                self.code.push(op::END);
                self.control_depth -= 1;

                self.u32_ranges = before_ranges;
                for name in mutated {
                    self.u32_ranges.remove(&name);
                }
                Ok(())
            }
            Stmt::While {
                condition, body, ..
            } => {
                let mut mutated = HashSet::new();
                collect_assigned_vars(body, &mut mutated);
                for name in &mutated {
                    self.u32_ranges.remove(name);
                }
                let head_ranges = self.u32_ranges.clone();

                // block $exit
                self.code.push(op::BLOCK);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let break_depth = self.control_depth;

                // loop $head
                self.code.push(op::LOOP);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let continue_depth = self.control_depth;

                self.emit_condition(condition)?;
                self.code.push(op::I32_EQZ);
                self.code.push(op::BR_IF);
                encode_uleb128(self.control_depth - break_depth, &mut self.code);

                self.loop_stack.push(LoopTargets {
                    break_depth,
                    continue_depth,
                });
                self.emit_stmts(body)?;
                self.loop_stack.pop();

                // br $head
                self.code.push(op::BR);
                encode_uleb128(self.control_depth - continue_depth, &mut self.code);

                // end loop, end block
                self.code.push(op::END);
                self.control_depth -= 1;
                self.code.push(op::END);
                self.control_depth -= 1;

                self.u32_ranges = head_ranges;
                Ok(())
            }
            Stmt::For {
                var,
                source: ForSource::Range { start, end },
                body,
                ..
            } => {
                // Allocate fresh locals so sibling/nested loops never alias.
                let var_idx = self.alloc_local(ValType::F64);
                let end_idx = self.alloc_local(ValType::F64);

                // Evaluate start and end ONCE outside the loop variable's scope.
                self.emit_expr(start)?;
                self.code.push(op::LOCAL_SET);
                encode_uleb128(var_idx, &mut self.code);

                self.emit_expr(end)?;
                self.code.push(op::LOCAL_SET);
                encode_uleb128(end_idx, &mut self.code);

                let mut mutated = HashSet::new();
                collect_assigned_vars(body, &mut mutated);
                let var_u32_range = if !mutated.contains(var) {
                    match (
                        eval_const_num(start).and_then(as_exact_u32),
                        eval_const_num(end).and_then(as_exact_u32),
                    ) {
                        (Some(s), Some(e)) if s < e => Some((s, e - 1)),
                        _ => None,
                    }
                } else {
                    None
                };

                // block $exit
                self.code.push(op::BLOCK);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let break_depth = self.control_depth;

                // loop $head
                self.code.push(op::LOOP);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let head_depth = self.control_depth;

                // if !(var < end) break $exit
                self.code.push(op::LOCAL_GET);
                encode_uleb128(var_idx, &mut self.code);
                self.code.push(op::LOCAL_GET);
                encode_uleb128(end_idx, &mut self.code);
                self.code.push(op::F64_LT);
                self.code.push(op::I32_EQZ);
                self.code.push(op::BR_IF);
                encode_uleb128(self.control_depth - break_depth, &mut self.code);

                // block $cont (so `continue` always runs `var = var + 1`)
                self.code.push(op::BLOCK);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let continue_depth = self.control_depth;

                for name in &mutated {
                    self.u32_ranges.remove(name);
                }
                let saved_ranges = self.u32_ranges.clone();
                let prev_var_range = match var_u32_range {
                    Some(range) => self.u32_ranges.insert(var.clone(), range),
                    None => self.u32_ranges.remove(var),
                };
                let prev = self.locals.insert(var.clone(), (var_idx, ValType::F64));
                self.loop_stack.push(LoopTargets {
                    break_depth,
                    continue_depth,
                });
                self.emit_stmts(body)?;
                self.loop_stack.pop();
                match prev {
                    Some(old) => {
                        self.locals.insert(var.clone(), old);
                    }
                    None => {
                        self.locals.remove(var);
                    }
                }
                self.u32_ranges = saved_ranges;
                match prev_var_range {
                    Some(old) => {
                        self.u32_ranges.insert(var.clone(), old);
                    }
                    None => {
                        self.u32_ranges.remove(var);
                    }
                }

                // end $cont
                self.code.push(op::END);
                self.control_depth -= 1;

                // var = var + 1
                self.code.push(op::LOCAL_GET);
                encode_uleb128(var_idx, &mut self.code);
                self.code.push(op::F64_CONST);
                encode_f64(1.0, &mut self.code);
                self.code.push(op::F64_ADD);
                self.code.push(op::LOCAL_SET);
                encode_uleb128(var_idx, &mut self.code);

                // br $head
                self.code.push(op::BR);
                encode_uleb128(self.control_depth - head_depth, &mut self.code);

                // end loop, end block
                self.code.push(op::END);
                self.control_depth -= 1;
                self.code.push(op::END);
                self.control_depth -= 1;
                Ok(())
            }
            Stmt::Break { .. } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'break' fora de loop".to_string())?;
                self.code.push(op::BR);
                encode_uleb128(self.control_depth - target.break_depth, &mut self.code);
                Ok(())
            }
            Stmt::Continue { .. } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'continue' fora de loop".to_string())?;
                self.code.push(op::BR);
                encode_uleb128(self.control_depth - target.continue_depth, &mut self.code);
                Ok(())
            }
            other => Err(format!("instrução não suportada em Wasm: {other:?}")),
        }
    }

    fn emit_condition(&mut self, cond: &Condition) -> Result<(), String> {
        match cond {
            Condition::Expr(e) => self.emit_expr(e),
            Condition::Distributed {
                left,
                logic,
                right,
                op: cmp,
                value,
                ..
            } => {
                // Match JS short-circuiting semantics: (left <op> value) (&&/||) (right <op> value)
                self.emit_distributed_cmp(left, *cmp, value)?;
                self.code.push(op::IF);
                self.code.push(ValType::I32.to_byte());
                match logic {
                    LogicOp::And => {
                        self.emit_distributed_cmp(right, *cmp, value)?;
                        self.code.push(op::ELSE);
                        self.code.push(op::I32_CONST);
                        encode_sleb128(0, &mut self.code);
                    }
                    LogicOp::Or => {
                        self.code.push(op::I32_CONST);
                        encode_sleb128(1, &mut self.code);
                        self.code.push(op::ELSE);
                        self.emit_distributed_cmp(right, *cmp, value)?;
                    }
                }
                self.code.push(op::END);
                Ok(())
            }
        }
    }

    fn emit_distributed_cmp(
        &mut self,
        var_name: &str,
        cmp: CompareOp,
        value: &Expr,
    ) -> Result<(), String> {
        let (idx, vt) = *self
            .locals
            .get(var_name)
            .ok_or_else(|| format!("variável local '{var_name}' não encontrada"))?;
        self.code.push(op::LOCAL_GET);
        encode_uleb128(idx, &mut self.code);
        self.emit_expr(value)?;
        let opcode = match (vt, cmp) {
            (ValType::F64, CompareOp::EqEq) => op::F64_EQ,
            (ValType::F64, CompareOp::NotEq) => op::F64_NE,
            (ValType::F64, CompareOp::Lt) => op::F64_LT,
            (ValType::F64, CompareOp::LtEq) => op::F64_LE,
            (ValType::F64, CompareOp::Gt) => op::F64_GT,
            (ValType::F64, CompareOp::GtEq) => op::F64_GE,
            (ValType::I32, CompareOp::EqEq) => op::I32_EQ,
            (ValType::I32, CompareOp::NotEq) => op::I32_NE,
            _ => return Err("comparação distribuída inválida em Wasm".to_string()),
        };
        self.code.push(opcode);
        Ok(())
    }

    fn infer_expr_type(&self, expr: &Expr) -> ValType {
        match &expr.kind {
            ExprKind::Number(_) => ValType::F64,
            ExprKind::Bool(_) => ValType::I32,
            ExprKind::Ident(name) => self.locals.get(name).map(|&(_, vt)| vt).unwrap_or(ValType::F64),
            ExprKind::Unary { op: UnaryOp::Neg, .. } => ValType::F64,
            ExprKind::Unary { op: UnaryOp::Not, .. } => ValType::I32,
            ExprKind::Binary { op, .. } => match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => ValType::F64,
                BinOp::EqEq
                | BinOp::NotEq
                | BinOp::Lt
                | BinOp::LtEq
                | BinOp::Gt
                | BinOp::GtEq
                | BinOp::Or
                | BinOp::And => ValType::I32,
            },
            ExprKind::FnCall { name, .. } => self.fn_returns.get(name).copied().unwrap_or(ValType::F64),
            ExprKind::Call { .. } => ValType::F64,
            _ => ValType::F64,
        }
    }

    fn emit_expr(&mut self, expr: &Expr) -> Result<(), String> {
        if matches!(
            &expr.kind,
            ExprKind::Unary {
                op: UnaryOp::Neg,
                ..
            } | ExprKind::Binary {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod,
                ..
            }
        ) {
            if let Some(folded) = eval_const_num(expr) {
                self.code.push(op::F64_CONST);
                encode_f64(folded, &mut self.code);
                return Ok(());
            }
        }

        match &expr.kind {
            ExprKind::Number(n) => {
                self.code.push(op::F64_CONST);
                encode_f64(*n, &mut self.code);
                Ok(())
            }
            ExprKind::Bool(b) => {
                self.code.push(op::I32_CONST);
                encode_sleb128(if *b { 1 } else { 0 }, &mut self.code);
                Ok(())
            }
            ExprKind::Ident(name) => {
                let (idx, _) = *self
                    .locals
                    .get(name)
                    .ok_or_else(|| format!("variável local '{name}' não encontrada"))?;
                self.code.push(op::LOCAL_GET);
                encode_uleb128(idx, &mut self.code);
                Ok(())
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: inner,
            } => {
                self.emit_expr(inner)?;
                self.code.push(op::F64_NEG);
                Ok(())
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => {
                self.emit_expr(inner)?;
                self.code.push(op::I32_EQZ);
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: BinOp::And,
                right,
            } => {
                // Short-circuit: (if (result i32) <left> (then <right>) (else 0))
                self.emit_expr(left)?;
                self.code.push(op::IF);
                self.code.push(ValType::I32.to_byte());
                self.emit_expr(right)?;
                self.code.push(op::ELSE);
                self.code.push(op::I32_CONST);
                encode_sleb128(0, &mut self.code);
                self.code.push(op::END);
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: BinOp::Or,
                right,
            } => {
                // Short-circuit: (if (result i32) <left> (then 1) (else <right>))
                self.emit_expr(left)?;
                self.code.push(op::IF);
                self.code.push(ValType::I32.to_byte());
                self.code.push(op::I32_CONST);
                encode_sleb128(1, &mut self.code);
                self.code.push(op::ELSE);
                self.emit_expr(right)?;
                self.code.push(op::END);
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: bin_op @ (BinOp::EqEq | BinOp::NotEq),
                right,
            } => {
                // Fast-path for `(a % b) == 0` / `(a % b) != 0` (and symmetric `0 == (a % b)`).
                let mod_pair = match (&left.kind, &right.kind) {
                    (
                        ExprKind::Binary {
                            left: a,
                            op: BinOp::Mod,
                            right: b,
                        },
                        _,
                    ) if is_const_zero(right) => Some((a.as_ref(), b.as_ref())),
                    (
                        _,
                        ExprKind::Binary {
                            left: a,
                            op: BinOp::Mod,
                            right: b,
                        },
                    ) if is_const_zero(left) => Some((a.as_ref(), b.as_ref())),
                    _ => None,
                };
                if let Some((a, b)) = mod_pair {
                    let is_eq = matches!(bin_op, BinOp::EqEq);
                    // Fast-path 3: statically proven `u32` operands with `b >= 1`
                    if self.can_use_u32_rem(a, b) {
                        self.emit_u32_operand(a)?;
                        self.emit_u32_operand(b)?;
                        self.code.push(op::I32_REM_U);
                        if is_eq {
                            self.code.push(op::I32_EQZ);
                        } else {
                            self.code.push(op::I32_CONST);
                            encode_sleb128(0, &mut self.code);
                            self.code.push(op::I32_NE);
                        }
                        return Ok(());
                    }
                    // Fast-path 1: constant finite non-zero divisor `b`
                    if let Some(b_val) = eval_const_num(b).filter(|v| v.is_finite() && *v != 0.0) {
                        self.emit_mod_eq_zero_const(a, b_val, is_eq)?;
                        return Ok(());
                    }
                    // Fast-path 2: dynamic divisor `b` (no copysign; |b|==Inf only when r!=0 && a==0)
                    self.emit_mod_eq_zero_dynamic(a, b, is_eq)?;
                    return Ok(());
                }

                let lhs_ty = self.infer_expr_type(left);
                self.emit_expr(left)?;
                self.emit_expr(right)?;
                let opcode = match (lhs_ty, bin_op) {
                    (ValType::I32, BinOp::EqEq) => op::I32_EQ,
                    (ValType::I32, BinOp::NotEq) => op::I32_NE,
                    (_, BinOp::EqEq) => op::F64_EQ,
                    (_, BinOp::NotEq) => op::F64_NE,
                    _ => unreachable!(),
                };
                self.code.push(opcode);
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: BinOp::Mod,
                right,
            } => {
                // Fast-path 3: statically proven `u32` operands with `b >= 1`
                if self.can_use_u32_rem(left, right) {
                    self.emit_u32_operand(left)?;
                    self.emit_u32_operand(right)?;
                    self.code.push(op::I32_REM_U);
                    self.code.push(op::F64_CONVERT_I32_U);
                    return Ok(());
                }
                // Fast-path 4: constant finite non-zero divisor `b` (preserves `-0` via copysign)
                if let Some(b_val) = eval_const_num(right).filter(|v| v.is_finite() && *v != 0.0) {
                    self.emit_js_remainder_const(left, b_val)?;
                    return Ok(());
                }
                // Evaluate both operands onto the value stack first so nested `%` never aliases scratch locals.
                self.emit_expr(left)?;
                self.emit_expr(right)?;
                self.emit_js_remainder();
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: bin_op,
                right,
            } => {
                let lhs_ty = self.infer_expr_type(left);
                self.emit_expr(left)?;
                self.emit_expr(right)?;
                let opcode = match (lhs_ty, bin_op) {
                    (_, BinOp::Add) => op::F64_ADD,
                    (_, BinOp::Sub) => op::F64_SUB,
                    (_, BinOp::Mul) => op::F64_MUL,
                    (_, BinOp::Div) => op::F64_DIV,
                    (ValType::I32, BinOp::EqEq) => op::I32_EQ,
                    (ValType::I32, BinOp::NotEq) => op::I32_NE,
                    (_, BinOp::EqEq) => op::F64_EQ,
                    (_, BinOp::NotEq) => op::F64_NE,
                    (_, BinOp::Lt) => op::F64_LT,
                    (_, BinOp::LtEq) => op::F64_LE,
                    (_, BinOp::Gt) => op::F64_GT,
                    (_, BinOp::GtEq) => op::F64_GE,
                    _ => return Err(format!("operador binário não suportado em Wasm: {bin_op:?}")),
                };
                self.code.push(opcode);
                Ok(())
            }
            ExprKind::FnCall { name, args } => {
                let func_idx = *self
                    .fn_indices
                    .get(name)
                    .ok_or_else(|| format!("função '{name}' não elegível para Wasm"))?;
                for arg in args {
                    self.emit_expr(arg)?;
                }
                self.code.push(op::CALL);
                encode_uleb128(func_idx, &mut self.code);
                Ok(())
            }
            ExprKind::Call {
                module,
                action,
                args,
            } if module == "math" => {
                for arg in args {
                    match arg {
                        CallArg::Expr(e) => self.emit_expr(e)?,
                        CallArg::Interpolated(_) => {
                            return Err("argumento interpolado não suportado em Wasm".to_string())
                        }
                    }
                }
                let opcode = match action.as_str() {
                    "sqrt" => op::F64_SQRT,
                    "abs" => op::F64_ABS,
                    "floor" => op::F64_FLOOR,
                    "ceil" => op::F64_CEIL,
                    "min" => op::F64_MIN,
                    "max" => op::F64_MAX,
                    other => return Err(format!("math:{other} não suportado em Wasm")),
                };
                self.code.push(opcode);
                Ok(())
            }
            other => Err(format!("expressão não suportada em Wasm: {other:?}")),
        }
    }

    /// Emits `a - trunc(a / b) * b` (or `a * (1/b)` when `b` is an exact normal power of 2)
    /// for a constant finite non-zero divisor `b`. Assumes `a` is already stored in `a_idx`.
    fn emit_trunc_rem_const(&mut self, a_idx: u32, b: f64) {
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        if let Some(recip) = exact_pow2_reciprocal(b) {
            self.code.push(op::F64_CONST);
            encode_f64(recip, &mut self.code);
            self.code.push(op::F64_MUL);
        } else {
            self.code.push(op::F64_CONST);
            encode_f64(b, &mut self.code);
            self.code.push(op::F64_DIV);
        }
        self.code.push(op::F64_TRUNC);
        self.code.push(op::F64_CONST);
        encode_f64(b, &mut self.code);
        self.code.push(op::F64_MUL);
        self.code.push(op::F64_SUB);
    }

    /// Fast-path 1: `(a % b) == 0` / `(a % b) != 0` with constant finite non-zero `b`.
    /// Omits `copysign(0.0, a)` and `|b| == Infinity` checks while preserving exact IEEE 754 results
    /// (`NaN % b == 0` -> `false`, `NaN % b != 0` -> `true`, `Infinity % b == 0` -> `false`).
    fn emit_mod_eq_zero_const(&mut self, a: &Expr, b: f64, is_eq: bool) -> Result<(), String> {
        let (a_idx, _, _) = self.get_rem_scratch();
        self.emit_expr(a)?;
        self.code.push(op::LOCAL_SET);
        encode_uleb128(a_idx, &mut self.code);
        self.emit_trunc_rem_const(a_idx, b);
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(if is_eq { op::F64_EQ } else { op::F64_NE });
        Ok(())
    }

    /// Fast-path 2: `(a % b) == 0` / `(a % b) != 0` with dynamic `b`.
    /// Omits `copysign(0.0, a)` and only checks `|b| == Infinity` when `r != 0.0 && a == 0.0`.
    fn emit_mod_eq_zero_dynamic(&mut self, a: &Expr, b: &Expr, is_eq: bool) -> Result<(), String> {
        let (a_idx, b_idx, _) = self.get_rem_scratch();
        // Evaluate both operands onto the stack first so nested `%` never aliases scratch locals.
        self.emit_expr(a)?;
        self.emit_expr(b)?;
        self.code.push(op::LOCAL_SET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::LOCAL_SET);
        encode_uleb128(a_idx, &mut self.code);

        // r = a - trunc(a / b) * b
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_DIV);
        self.code.push(op::F64_TRUNC);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_MUL);
        self.code.push(op::F64_SUB);
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::F64_EQ);
        self.code.push(op::IF);
        self.code.push(ValType::I32.to_byte());
        // r == 0.0 => true for `== 0`, false for `!= 0`
        self.code.push(op::I32_CONST);
        encode_sleb128(if is_eq { 1 } else { 0 }, &mut self.code);
        self.code.push(op::ELSE);
        // Handle `0 % Infinity == 0` and `-0 % -Infinity == 0` only off the hot path.
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::F64_EQ);
        self.code.push(op::IF);
        self.code.push(ValType::I32.to_byte());
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_ABS);
        self.code.push(op::F64_CONST);
        encode_f64(f64::INFINITY, &mut self.code);
        self.code.push(if is_eq { op::F64_EQ } else { op::F64_NE });
        self.code.push(op::ELSE);
        self.code.push(op::I32_CONST);
        encode_sleb128(if is_eq { 0 } else { 1 }, &mut self.code);
        self.code.push(op::END);
        self.code.push(op::END);
        Ok(())
    }

    /// Fast-path 4: `a % b` value with constant finite non-zero `b`.
    /// Omits `|b| == Infinity` while preserving `-0` via `f64.copysign(0.0, a)` when `r == 0.0`.
    fn emit_js_remainder_const(&mut self, a: &Expr, b: f64) -> Result<(), String> {
        let (a_idx, _, r_idx) = self.get_rem_scratch();
        self.emit_expr(a)?;
        self.code.push(op::LOCAL_SET);
        encode_uleb128(a_idx, &mut self.code);
        self.emit_trunc_rem_const(a_idx, b);
        self.code.push(op::LOCAL_TEE);
        encode_uleb128(r_idx, &mut self.code);
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::F64_EQ);
        self.code.push(op::IF);
        self.code.push(ValType::F64.to_byte());
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::F64_COPYSIGN);
        self.code.push(op::ELSE);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(r_idx, &mut self.code);
        self.code.push(op::END);
        Ok(())
    }

    /// Emits ECMAScript-exact `a % b` on `f64`, popping `[a, b]` from the stack and pushing the result.
    ///
    /// Handles:
    /// - `|b| == Infinity`: returns `a` if `|a| < Infinity`, else `NaN`
    /// - `b == 0` or `|a| == Infinity` or `NaN`: naturally yields `NaN`
    /// - `-0 % 3`, `-0 % -3`, `-3 % 3`: preserves `-0` via `f64.copysign(0.0, a)` when `r == 0.0`
    fn emit_js_remainder(&mut self) {
        let (a_idx, b_idx, r_idx) = self.get_rem_scratch();
        // Pop right (b) then left (a).
        self.code.push(op::LOCAL_SET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::LOCAL_SET);
        encode_uleb128(a_idx, &mut self.code);

        // if f64.abs(b) == Infinity
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_ABS);
        self.code.push(op::F64_CONST);
        encode_f64(f64::INFINITY, &mut self.code);
        self.code.push(op::F64_EQ);
        self.code.push(op::IF);
        self.code.push(ValType::F64.to_byte());

        // then: if f64.abs(a) < Infinity then a else NaN
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::F64_ABS);
        self.code.push(op::F64_CONST);
        encode_f64(f64::INFINITY, &mut self.code);
        self.code.push(op::F64_LT);
        self.code.push(op::IF);
        self.code.push(ValType::F64.to_byte());
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::ELSE);
        self.code.push(op::F64_CONST);
        encode_f64(f64::NAN, &mut self.code);
        self.code.push(op::END);

        // else: r = a - trunc(a / b) * b; if r == 0.0 then copysign(0.0, a) else r
        self.code.push(op::ELSE);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_DIV);
        self.code.push(op::F64_TRUNC);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(b_idx, &mut self.code);
        self.code.push(op::F64_MUL);
        self.code.push(op::F64_SUB);
        self.code.push(op::LOCAL_TEE);
        encode_uleb128(r_idx, &mut self.code);
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::F64_EQ);
        self.code.push(op::IF);
        self.code.push(ValType::F64.to_byte());
        self.code.push(op::F64_CONST);
        encode_f64(0.0, &mut self.code);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(a_idx, &mut self.code);
        self.code.push(op::F64_COPYSIGN);
        self.code.push(op::ELSE);
        self.code.push(op::LOCAL_GET);
        encode_uleb128(r_idx, &mut self.code);
        self.code.push(op::END);

        self.code.push(op::END);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trix::lexer::Span;

    fn span() -> Span {
        Span { start: 0, end: 0 }
    }

    fn num(n: f64) -> Expr {
        Expr {
            kind: ExprKind::Number(n),
            span: span(),
        }
    }

    fn neg(e: Expr) -> Expr {
        Expr {
            kind: ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(e),
            },
            span: span(),
        }
    }

    fn bin(l: Expr, op: BinOp, r: Expr) -> Expr {
        Expr {
            kind: ExprKind::Binary {
                left: Box::new(l),
                op,
                right: Box::new(r),
            },
            span: span(),
        }
    }

    #[test]
    fn eval_const_num_strict_rules() {
        assert_eq!(eval_const_num(&bin(num(2.0), BinOp::Add, num(3.0))), Some(5.0));
        assert_eq!(eval_const_num(&bin(num(10.0), BinOp::Mod, num(3.0))), Some(1.0));
        assert_eq!(eval_const_num(&bin(neg(num(7.0)), BinOp::Mod, num(2.0))), Some(-1.0));
        assert_eq!(eval_const_num(&neg(neg(num(5.0)))), Some(5.0));
        // Must NOT fold non-finite or -0.0
        assert_eq!(eval_const_num(&bin(num(1.0), BinOp::Div, num(0.0))), None);
        assert_eq!(eval_const_num(&bin(num(0.0), BinOp::Div, num(0.0))), None);
        assert_eq!(eval_const_num(&bin(num(10.0), BinOp::Mod, num(0.0))), None);
        assert_eq!(eval_const_num(&neg(num(0.0))), None);
        assert_eq!(eval_const_num(&num(-0.0)), None);
        assert_eq!(eval_const_num(&bin(neg(num(1.0)), BinOp::Mul, num(0.0))), None);
        assert_eq!(eval_const_num(&bin(neg(num(6.0)), BinOp::Mod, num(3.0))), None);
        assert_eq!(eval_const_num(&bin(num(1e308), BinOp::Mul, num(10.0))), None);
        assert_eq!(eval_const_num(&bin(num(1e308), BinOp::Add, num(1e308))), None);
        // Operand is -0.0 => must NOT fold even if outer op yields finite non-zero
        assert_eq!(eval_const_num(&bin(neg(num(0.0)), BinOp::Add, num(1.0))), None);
    }

    #[test]
    fn exact_pow2_reciprocal_bounds() {
        assert_eq!(exact_pow2_reciprocal(2.0), Some(0.5));
        assert_eq!(exact_pow2_reciprocal(4.0), Some(0.25));
        assert_eq!(exact_pow2_reciprocal(-8.0), Some(-0.125));
        assert_eq!(exact_pow2_reciprocal(0.5), Some(2.0));
        assert_eq!(exact_pow2_reciprocal(3.0), None);
        assert_eq!(exact_pow2_reciprocal(2.5), None);
        assert_eq!(exact_pow2_reciprocal(0.0), None);
        assert_eq!(exact_pow2_reciprocal(-0.0), None);
        assert_eq!(exact_pow2_reciprocal(f64::INFINITY), None);
        assert_eq!(exact_pow2_reciprocal(f64::NAN), None);
        // Outside [1e-300, 1e300]
        assert_eq!(exact_pow2_reciprocal(f64::from_bits(1)), None); // smallest subnormal
        assert_eq!(exact_pow2_reciprocal(1e-305), None);
        assert_eq!(exact_pow2_reciprocal(2.0_f64.powi(1000)), None);
    }
}
