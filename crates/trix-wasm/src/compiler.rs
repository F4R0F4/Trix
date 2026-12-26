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
    /// Map of accelerated `fn_name -> returns_bool` for functions delegated directly
    /// without a JS bridge wrapper.
    pub functions: HashMap<String, bool>,
    /// True when the module imports `env.oob` and exports linear memory + heap helpers.
    pub needs_oob_import: bool,
    /// JS bridge preamble emitted after `_wasmExports` (only when memory wrappers are emitted).
    pub bridge_preamble: Option<String>,
    /// Custom JS wrapper definitions for functions requiring marshaling or heap reset.
    pub fn_wrappers: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WasmType {
    Num,
    Bool,
    ListNum,
    Struct(String),
}

impl WasmType {
    fn to_val_type(&self) -> ValType {
        match self {
            WasmType::Num => ValType::F64,
            WasmType::Bool | WasmType::ListNum | WasmType::Struct(_) => ValType::I32,
        }
    }

    fn is_heap_ref(&self) -> bool {
        matches!(self, WasmType::ListNum | WasmType::Struct(_))
    }
}

#[derive(Debug, Clone)]
struct FieldLayout {
    name: String,
    wasm_type: WasmType, // Num or Bool
    offset: u32,
}

#[derive(Debug, Clone)]
struct StructLayout {
    fields: Vec<FieldLayout>,
    field_map: HashMap<String, usize>,
    total_size: u32,
}

#[derive(Debug, Clone)]
struct FnSig {
    params: Vec<WasmType>,
    ret: WasmType,
}

#[derive(Debug, Clone, Copy)]
struct HeapHelpers {
    alloc: u32,
    list_new: u32,
    list_push: u32,
    list_get: u32,
    list_set: u32,
}

fn align_up(value: u32, align: u32) -> u32 {
    (value + align - 1) & !(align - 1)
}

fn compute_struct_layouts(program: &Program) -> HashMap<String, StructLayout> {
    let mut layouts = HashMap::new();
    for item in &program.items {
        if let TopLevelItem::StructDef(def) = item {
            let mut offset = 0u32;
            let mut fields = Vec::new();
            let mut field_map = HashMap::new();
            let mut scalar = true;
            for decl in &def.fields {
                let (wasm_type, size, align) = match decl.var_type {
                    VarType::Num => (WasmType::Num, 8u32, 8u32),
                    VarType::Bool => (WasmType::Bool, 4u32, 4u32),
                    _ => {
                        scalar = false;
                        break;
                    }
                };
                for fname in &decl.names {
                    offset = align_up(offset, align);
                    let idx = fields.len();
                    fields.push(FieldLayout {
                        name: fname.clone(),
                        wasm_type: wasm_type.clone(),
                        offset,
                    });
                    field_map.insert(fname.clone(), idx);
                    offset += size;
                }
            }
            if scalar {
                let total_size = align_up(offset, 8).max(8);
                layouts.insert(
                    def.name.clone(),
                    StructLayout {
                        fields,
                        field_map,
                        total_size,
                    },
                );
            }
        }
    }
    layouts
}

pub fn compile_program(
    program: &Program,
    _ctx: &SemanticContext,
) -> Result<Option<WasmArtifact>, String> {
    let mut all_fns: Vec<&FnDef> = Vec::new();
    for item in &program.items {
        if let TopLevelItem::FnDef(f) = item {
            all_fns.push(f);
        }
    }

    if all_fns.is_empty() {
        return Ok(None);
    }

    let structs = compute_struct_layouts(program);

    // Collect signatures for functions whose param/return types are supported in Wasm.
    let mut fn_sigs: HashMap<String, FnSig> = HashMap::new();
    for f in &all_fns {
        let Some(ret) = var_type_to_wasm(&f.return_type, &structs) else {
            continue;
        };
        let mut params = Vec::with_capacity(f.params.len());
        let mut ok = true;
        for p in &f.params {
            if let Some(wt) = var_type_to_wasm(&p.var_type, &structs) {
                params.push(wt);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            fn_sigs.insert(f.name.clone(), FnSig { params, ret });
        }
    }

    // Fixed-point eligibility analysis
    let mut eligible: HashSet<String> = fn_sigs.keys().cloned().collect();

    loop {
        let mut to_remove = Vec::new();
        for f in &all_fns {
            if !eligible.contains(&f.name) {
                continue;
            }
            let sig = &fn_sigs[&f.name];
            let mut env: HashMap<String, WasmType> = HashMap::new();
            for (p, wt) in f.params.iter().zip(sig.params.iter()) {
                env.insert(p.name.clone(), wt.clone());
            }
            let checker = EligCtx {
                structs: &structs,
                fn_sigs: &fn_sigs,
                eligible: &eligible,
                ret_type: &sig.ret,
            };
            if !checker.check_stmts(&f.body, &mut env) {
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

    // Determine which eligible functions touch linear memory (directly or transitively).
    let mut fn_uses_heap: HashMap<String, bool> = HashMap::new();
    for f in &eligible_fns {
        let sig = &fn_sigs[&f.name];
        let direct = sig.ret.is_heap_ref()
            || sig.params.iter().any(WasmType::is_heap_ref)
            || stmts_use_heap(&f.body, &structs);
        fn_uses_heap.insert(f.name.clone(), direct);
    }
    loop {
        let mut changed = false;
        for f in &eligible_fns {
            if fn_uses_heap[&f.name] {
                continue;
            }
            if stmts_call_any(&f.body, &fn_uses_heap) {
                fn_uses_heap.insert(f.name.clone(), true);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let uses_memory = fn_uses_heap.values().any(|&v| v);

    let mut module = ModuleBuilder::new();
    let heap_helpers = if uses_memory {
        // Import 0: env.oob () -> ()
        let void_ty = module.add_type(FuncType {
            params: vec![],
            results: vec![],
        });
        let oob_idx = module.add_import_func("env", "oob", void_ty);

        // Memory 0: 1 page initial (64 KiB), exported as "memory"
        let mem_idx = module.add_memory(1, None);
        module.add_export_memory("memory", mem_idx);

        // Global 0: mutable i32 __heap_ptr = 16
        let _heap_ptr_global = module.add_global_i32(true, 16);

        // Helper function types & registrations
        let alloc_ty = module.add_type(FuncType {
            params: vec![ValType::I32],
            results: vec![ValType::I32],
        });
        let alloc_idx = module.add_function(alloc_ty);
        module.add_export_func("__trix_alloc", alloc_idx);

        let reset_idx = module.add_function(void_ty);
        module.add_export_func("__trix_reset_heap", reset_idx);

        let list_new_idx = module.add_function(alloc_ty);
        module.add_export_func("__trix_list_new", list_new_idx);

        let list_push_ty = module.add_type(FuncType {
            params: vec![ValType::I32, ValType::F64],
            results: vec![],
        });
        let list_push_idx = module.add_function(list_push_ty);

        let list_get_ty = module.add_type(FuncType {
            params: vec![ValType::I32, ValType::F64],
            results: vec![ValType::F64],
        });
        let list_get_idx = module.add_function(list_get_ty);

        let list_set_ty = module.add_type(FuncType {
            params: vec![ValType::I32, ValType::F64, ValType::F64],
            results: vec![],
        });
        let list_set_idx = module.add_function(list_set_ty);

        // Emit helper code bodies in exact registration order
        let (l, c) = build_alloc_fn();
        module.add_code(l, c);
        let (l, c) = build_reset_heap_fn();
        module.add_code(l, c);
        let (l, c) = build_list_new_fn(alloc_idx);
        module.add_code(l, c);
        let (l, c) = build_list_push_fn(alloc_idx);
        module.add_code(l, c);
        let (l, c) = build_list_get_fn(oob_idx);
        module.add_code(l, c);
        let (l, c) = build_list_set_fn(oob_idx);
        module.add_code(l, c);

        Some(HeapHelpers {
            alloc: alloc_idx,
            list_new: list_new_idx,
            list_push: list_push_idx,
            list_get: list_get_idx,
            list_set: list_set_idx,
        })
    } else {
        None
    };

    let mut fn_indices: HashMap<String, u32> = HashMap::new();
    let mut functions_map: HashMap<String, bool> = HashMap::new();
    let mut fn_wrappers: HashMap<String, String> = HashMap::new();
    let mut sig_uses_list = false;
    let mut sig_structs: HashSet<String> = HashSet::new();

    for f in &eligible_fns {
        let sig = &fn_sigs[&f.name];
        let params: Vec<ValType> = sig.params.iter().map(WasmType::to_val_type).collect();
        let ret = sig.ret.to_val_type();
        let type_idx = module.add_type(FuncType {
            params,
            results: vec![ret],
        });
        let func_idx = module.add_function(type_idx);
        module.add_export_func(f.name.clone(), func_idx);
        fn_indices.insert(f.name.clone(), func_idx);

        if fn_uses_heap[&f.name] {
            for pt in &sig.params {
                match pt {
                    WasmType::ListNum => sig_uses_list = true,
                    WasmType::Struct(s) => {
                        sig_structs.insert(s.clone());
                    }
                    _ => {}
                }
            }
            match &sig.ret {
                WasmType::ListNum => sig_uses_list = true,
                WasmType::Struct(s) => {
                    sig_structs.insert(s.clone());
                }
                _ => {}
            }
            fn_wrappers.insert(f.name.clone(), build_fn_wrapper(f, sig));
        } else {
            functions_map.insert(f.name.clone(), sig.ret == WasmType::Bool);
        }
    }

    for f in &eligible_fns {
        let mut fc = FnCompiler::new(f, &structs, &fn_sigs, &fn_indices, heap_helpers);
        fc.compile_body(&f.body)?;
        let (locals, code) = fc.finish();
        module.add_code(locals, code);
    }

    let bridge_preamble = if !fn_wrappers.is_empty() {
        Some(build_bridge_preamble(sig_uses_list, &sig_structs, &structs))
    } else {
        None
    };

    let bytes = module.finish();
    let base64 = encode_base64(&bytes);
    Ok(Some(WasmArtifact {
        bytes,
        base64,
        functions: functions_map,
        needs_oob_import: uses_memory,
        bridge_preamble,
        fn_wrappers,
    }))
}

fn var_type_to_wasm(ty: &VarType, structs: &HashMap<String, StructLayout>) -> Option<WasmType> {
    match ty {
        VarType::Num => Some(WasmType::Num),
        VarType::Bool => Some(WasmType::Bool),
        VarType::List(inner) if matches!(inner.as_ref(), VarType::Num) => Some(WasmType::ListNum),
        VarType::Struct(name) if structs.contains_key(name) => Some(WasmType::Struct(name.clone())),
        _ => None,
    }
}

fn stmts_use_heap(stmts: &[Stmt], structs: &HashMap<String, StructLayout>) -> bool {
    stmts.iter().any(|s| stmt_uses_heap(s, structs))
}

fn stmt_uses_heap(stmt: &Stmt, structs: &HashMap<String, StructLayout>) -> bool {
    match stmt {
        Stmt::LocalVars { decls, .. } => decls.iter().any(|d| {
            matches!(
                d.var_type,
                VarType::List(_) | VarType::Struct(_)
            )
        }),
        Stmt::Attribute { value, .. } | Stmt::Return { value, .. } => expr_uses_heap(value, structs),
        Stmt::AttributeIndex { .. } | Stmt::AttributePath { .. } => true,
        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            cond_uses_heap(condition, structs)
                || stmts_use_heap(then_body, structs)
                || else_body
                    .as_deref()
                    .is_some_and(|eb| stmts_use_heap(eb, structs))
        }
        Stmt::While {
            condition, body, ..
        } => cond_uses_heap(condition, structs) || stmts_use_heap(body, structs),
        Stmt::For { source, body, .. } => {
            let src_heap = match source {
                ForSource::Range { start, end } => {
                    expr_uses_heap(start, structs) || expr_uses_heap(end, structs)
                }
                ForSource::Iterable(_) => true,
            };
            src_heap || stmts_use_heap(body, structs)
        }
        Stmt::Call { module, action, .. } => module == "list" && action == "push",
        Stmt::Pipe { steps, .. } => stmts_use_heap(steps, structs),
        _ => false,
    }
}

fn cond_uses_heap(cond: &Condition, structs: &HashMap<String, StructLayout>) -> bool {
    match cond {
        Condition::Expr(e) => expr_uses_heap(e, structs),
        Condition::Distributed { value, .. } => expr_uses_heap(value, structs),
    }
}

fn expr_uses_heap(expr: &Expr, structs: &HashMap<String, StructLayout>) -> bool {
    match &expr.kind {
        ExprKind::ListLit(_)
        | ExprKind::Index { .. }
        | ExprKind::StructLit { .. }
        | ExprKind::FieldAccess { .. } => true,
        ExprKind::Unary { expr, .. } => expr_uses_heap(expr, structs),
        ExprKind::Binary { left, right, .. } => {
            expr_uses_heap(left, structs) || expr_uses_heap(right, structs)
        }
        ExprKind::FnCall { name, args } => {
            (args.is_empty() && structs.contains_key(name))
                || args.iter().any(|a| expr_uses_heap(a, structs))
        }
        ExprKind::Call {
            module,
            action,
            args,
        } => {
            (module == "list" && action == "len")
                || args.iter().any(|a| match a {
                    CallArg::Expr(e) => expr_uses_heap(e, structs),
                    CallArg::Interpolated(parts) => {
                        parts.iter().any(|e| expr_uses_heap(e, structs))
                    }
                })
        }
        _ => false,
    }
}

fn stmts_call_any(stmts: &[Stmt], targets: &HashMap<String, bool>) -> bool {
    stmts.iter().any(|s| stmt_calls_any(s, targets))
}

fn stmt_calls_any(stmt: &Stmt, targets: &HashMap<String, bool>) -> bool {
    match stmt {
        Stmt::Attribute { value, .. } | Stmt::Return { value, .. } => expr_calls_any(value, targets),
        Stmt::AttributeIndex { index, value, .. } => {
            expr_calls_any(index, targets) || expr_calls_any(value, targets)
        }
        Stmt::AttributePath { value, .. } => expr_calls_any(value, targets),
        Stmt::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            cond_calls_any(condition, targets)
                || stmts_call_any(then_body, targets)
                || else_body
                    .as_deref()
                    .is_some_and(|eb| stmts_call_any(eb, targets))
        }
        Stmt::While {
            condition, body, ..
        } => cond_calls_any(condition, targets) || stmts_call_any(body, targets),
        Stmt::For { source, body, .. } => {
            let s = match source {
                ForSource::Range { start, end } => {
                    expr_calls_any(start, targets) || expr_calls_any(end, targets)
                }
                ForSource::Iterable(e) => expr_calls_any(e, targets),
            };
            s || stmts_call_any(body, targets)
        }
        Stmt::Call { args, .. } => args.iter().any(|a| match a {
            CallArg::Expr(e) => expr_calls_any(e, targets),
            CallArg::Interpolated(parts) => parts.iter().any(|e| expr_calls_any(e, targets)),
        }),
        Stmt::Pipe { steps, .. } => stmts_call_any(steps, targets),
        _ => false,
    }
}

fn cond_calls_any(cond: &Condition, targets: &HashMap<String, bool>) -> bool {
    match cond {
        Condition::Expr(e) => expr_calls_any(e, targets),
        Condition::Distributed { value, .. } => expr_calls_any(value, targets),
    }
}

fn expr_calls_any(expr: &Expr, targets: &HashMap<String, bool>) -> bool {
    match &expr.kind {
        ExprKind::FnCall { name, args } => {
            targets.get(name).copied().unwrap_or(false)
                || args.iter().any(|a| expr_calls_any(a, targets))
        }
        ExprKind::Unary { expr, .. } => expr_calls_any(expr, targets),
        ExprKind::Binary { left, right, .. } => {
            expr_calls_any(left, targets) || expr_calls_any(right, targets)
        }
        ExprKind::ListLit(elems) => elems.iter().any(|e| expr_calls_any(e, targets)),
        ExprKind::Index { target, index } => {
            expr_calls_any(target, targets) || expr_calls_any(index, targets)
        }
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_calls_any(e, targets))
        }
        ExprKind::FieldAccess { target, .. } => expr_calls_any(target, targets),
        ExprKind::Call { args, .. } => args.iter().any(|a| match a {
            CallArg::Expr(e) => expr_calls_any(e, targets),
            CallArg::Interpolated(parts) => parts.iter().any(|e| expr_calls_any(e, targets)),
        }),
        _ => false,
    }
}

struct EligCtx<'a> {
    structs: &'a HashMap<String, StructLayout>,
    fn_sigs: &'a HashMap<String, FnSig>,
    eligible: &'a HashSet<String>,
    ret_type: &'a WasmType,
}

impl<'a> EligCtx<'a> {
    fn check_stmts(&self, stmts: &[Stmt], env: &mut HashMap<String, WasmType>) -> bool {
        stmts.iter().all(|s| self.check_stmt(s, env))
    }

    fn check_stmt(&self, stmt: &Stmt, env: &mut HashMap<String, WasmType>) -> bool {
        match stmt {
            Stmt::LocalVars { decls, .. } => {
                for decl in decls {
                    let Some(wt) = var_type_to_wasm(&decl.var_type, self.structs) else {
                        return false;
                    };
                    for name in &decl.names {
                        env.insert(name.clone(), wt.clone());
                    }
                }
                true
            }
            Stmt::Attribute { target, value, .. } => {
                let Some(expected) = env.get(target).cloned() else {
                    return false;
                };
                self.infer_expr(value, env, Some(&expected)) == Some(expected)
            }
            Stmt::AttributeIndex {
                target,
                index,
                value,
                ..
            } => {
                matches!(env.get(target), Some(WasmType::ListNum))
                    && self.infer_expr(index, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                    && self.infer_expr(value, env, Some(&WasmType::Num)) == Some(WasmType::Num)
            }
            Stmt::AttributePath {
                target,
                steps,
                value,
                ..
            } => {
                if steps.len() != 1 {
                    return false;
                }
                let AccessStep::Field(ref fname) = steps[0] else {
                    return false;
                };
                let Some(WasmType::Struct(sname)) = env.get(target) else {
                    return false;
                };
                let Some(layout) = self.structs.get(sname) else {
                    return false;
                };
                let Some(&fidx) = layout.field_map.get(fname) else {
                    return false;
                };
                let fty = &layout.fields[fidx].wasm_type;
                self.infer_expr(value, env, Some(fty)).as_ref() == Some(fty)
            }
            Stmt::Return { value, .. } => {
                self.infer_expr(value, env, Some(self.ret_type)).as_ref() == Some(self.ret_type)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                if !self.check_cond(condition, env) {
                    return false;
                }
                if !self.check_stmts(then_body, env) {
                    return false;
                }
                if let Some(eb) = else_body {
                    if !self.check_stmts(eb, env) {
                        return false;
                    }
                }
                true
            }
            Stmt::While {
                condition, body, ..
            } => self.check_cond(condition, env) && self.check_stmts(body, env),
            Stmt::For {
                var,
                source: ForSource::Range { start, end },
                body,
                ..
            } => {
                if self.infer_expr(start, env, Some(&WasmType::Num)) != Some(WasmType::Num)
                    || self.infer_expr(end, env, Some(&WasmType::Num)) != Some(WasmType::Num)
                {
                    return false;
                }
                let prev = env.insert(var.clone(), WasmType::Num);
                let ok = self.check_stmts(body, env);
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
            Stmt::For {
                var,
                source: ForSource::Iterable(iterable),
                body,
                ..
            } => {
                if self.infer_expr(iterable, env, Some(&WasmType::ListNum))
                    != Some(WasmType::ListNum)
                {
                    return false;
                }
                let prev = env.insert(var.clone(), WasmType::Num);
                let ok = self.check_stmts(body, env);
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
            Stmt::Pipe { steps, .. } => self.check_stmts(steps, env),
            Stmt::Call {
                module,
                action,
                args,
                ..
            } => {
                if module != "list" || action != "push" || args.len() != 2 {
                    return false;
                }
                let (CallArg::Expr(list_expr), CallArg::Expr(val_expr)) = (&args[0], &args[1])
                else {
                    return false;
                };
                self.infer_expr(list_expr, env, Some(&WasmType::ListNum))
                    == Some(WasmType::ListNum)
                    && self.infer_expr(val_expr, env, Some(&WasmType::Num)) == Some(WasmType::Num)
            }
            // Unsupported statements fall back to JS
            Stmt::LetFormula { .. }
            | Stmt::Load { .. }
            | Stmt::Kill { .. }
            | Stmt::TryCatch { .. }
            | Stmt::Throw { .. } => false,
        }
    }

    fn check_cond(&self, cond: &Condition, env: &HashMap<String, WasmType>) -> bool {
        match cond {
            Condition::Expr(e) => self.infer_expr(e, env, Some(&WasmType::Bool)) == Some(WasmType::Bool),
            Condition::Distributed {
                left,
                right,
                op: cmp,
                value,
                ..
            } => {
                let (Some(lt), Some(rt)) = (env.get(left), env.get(right)) else {
                    return false;
                };
                if lt != rt {
                    return false;
                }
                match lt {
                    WasmType::Num => {
                        self.infer_expr(value, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                    }
                    WasmType::Bool => {
                        matches!(cmp, CompareOp::EqEq | CompareOp::NotEq)
                            && self.infer_expr(value, env, Some(&WasmType::Bool))
                                == Some(WasmType::Bool)
                    }
                    _ => false,
                }
            }
        }
    }

    fn infer_expr(
        &self,
        expr: &Expr,
        env: &HashMap<String, WasmType>,
        expected: Option<&WasmType>,
    ) -> Option<WasmType> {
        match &expr.kind {
            ExprKind::Number(_) => Some(WasmType::Num),
            ExprKind::Bool(_) => Some(WasmType::Bool),
            ExprKind::Ident(name) => env.get(name).cloned(),
            ExprKind::Unary { op, expr } => match op {
                UnaryOp::Neg => {
                    (self.infer_expr(expr, env, Some(&WasmType::Num)) == Some(WasmType::Num))
                        .then_some(WasmType::Num)
                }
                UnaryOp::Not => {
                    (self.infer_expr(expr, env, Some(&WasmType::Bool)) == Some(WasmType::Bool))
                        .then_some(WasmType::Bool)
                }
            },
            ExprKind::Binary { left, op, right } => match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                    (self.infer_expr(left, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                        && self.infer_expr(right, env, Some(&WasmType::Num)) == Some(WasmType::Num))
                        .then_some(WasmType::Num)
                }
                BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                    (self.infer_expr(left, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                        && self.infer_expr(right, env, Some(&WasmType::Num)) == Some(WasmType::Num))
                        .then_some(WasmType::Bool)
                }
                BinOp::EqEq | BinOp::NotEq => {
                    let lt = self.infer_expr(left, env, None)?;
                    let rt = self.infer_expr(right, env, None)?;
                    if lt == rt && matches!(lt, WasmType::Num | WasmType::Bool) {
                        Some(WasmType::Bool)
                    } else {
                        None
                    }
                }
                BinOp::Or | BinOp::And => {
                    (self.infer_expr(left, env, Some(&WasmType::Bool)) == Some(WasmType::Bool)
                        && self.infer_expr(right, env, Some(&WasmType::Bool))
                            == Some(WasmType::Bool))
                        .then_some(WasmType::Bool)
                }
            },
            ExprKind::FnCall { name, args } => {
                // Zero-arg `StructName()` default constructor parses as `FnCall`.
                if args.is_empty() && self.structs.contains_key(name) {
                    return Some(WasmType::Struct(name.clone()));
                }
                if !self.eligible.contains(name) {
                    return None;
                }
                let sig = self.fn_sigs.get(name)?;
                if args.len() != sig.params.len() {
                    return None;
                }
                for (arg, pty) in args.iter().zip(sig.params.iter()) {
                    if self.infer_expr(arg, env, Some(pty)).as_ref() != Some(pty) {
                        return None;
                    }
                }
                Some(sig.ret.clone())
            }
            ExprKind::Call {
                module,
                action,
                args,
            } => {
                if module == "math" {
                    let expected_arity = match action.as_str() {
                        "sqrt" | "abs" | "floor" | "ceil" => 1,
                        "min" | "max" => 2,
                        _ => return None,
                    };
                    if args.len() != expected_arity {
                        return None;
                    }
                    let ok = args.iter().all(|arg| match arg {
                        CallArg::Expr(e) => {
                            self.infer_expr(e, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                        }
                        CallArg::Interpolated(_) => false,
                    });
                    ok.then_some(WasmType::Num)
                } else if module == "list" && action == "len" && args.len() == 1 {
                    let CallArg::Expr(e) = &args[0] else {
                        return None;
                    };
                    (self.infer_expr(e, env, Some(&WasmType::ListNum)) == Some(WasmType::ListNum))
                        .then_some(WasmType::Num)
                } else {
                    None
                }
            }
            ExprKind::ListLit(elems) => {
                if elems.is_empty() {
                    (expected == Some(&WasmType::ListNum)).then_some(WasmType::ListNum)
                } else {
                    let ok = elems.iter().all(|e| {
                        self.infer_expr(e, env, Some(&WasmType::Num)) == Some(WasmType::Num)
                    });
                    ok.then_some(WasmType::ListNum)
                }
            }
            ExprKind::Index { target, index } => {
                let ok = self.infer_expr(target, env, Some(&WasmType::ListNum))
                    == Some(WasmType::ListNum)
                    && self.infer_expr(index, env, Some(&WasmType::Num)) == Some(WasmType::Num);
                ok.then_some(WasmType::Num)
            }
            ExprKind::StructLit { name, fields } => {
                let layout = self.structs.get(name)?;
                let ok = fields.iter().all(|(fname, fexpr)| {
                    let Some(&fidx) = layout.field_map.get(fname) else {
                        return false;
                    };
                    let fty = &layout.fields[fidx].wasm_type;
                    self.infer_expr(fexpr, env, Some(fty)).as_ref() == Some(fty)
                });
                ok.then_some(WasmType::Struct(name.clone()))
            }
            ExprKind::FieldAccess { target, field } => {
                let Some(WasmType::Struct(sname)) = self.infer_expr(target, env, None) else {
                    return None;
                };
                let layout = self.structs.get(&sname)?;
                let &fidx = layout.field_map.get(field)?;
                Some(layout.fields[fidx].wasm_type.clone())
            }
            ExprKind::StringLit(_) | ExprKind::MapLit(_) => None,
        }
    }
}

fn emit_i32_load(code: &mut Vec<u8>, offset: u32) {
    code.push(op::I32_LOAD);
    encode_uleb128(2, code); // align = 4 bytes
    encode_uleb128(offset, code);
}

fn emit_i32_store(code: &mut Vec<u8>, offset: u32) {
    code.push(op::I32_STORE);
    encode_uleb128(2, code); // align = 4 bytes
    encode_uleb128(offset, code);
}

fn emit_f64_load(code: &mut Vec<u8>, offset: u32) {
    code.push(op::F64_LOAD);
    encode_uleb128(3, code); // align = 8 bytes
    encode_uleb128(offset, code);
}

fn emit_f64_store(code: &mut Vec<u8>, offset: u32) {
    code.push(op::F64_STORE);
    encode_uleb128(3, code); // align = 8 bytes
    encode_uleb128(offset, code);
}

/// `__trix_alloc(size: i32) -> i32`: bump allocator aligned to 8 bytes with `memory.grow`.
fn build_alloc_fn() -> (Vec<(u32, ValType)>, Vec<u8>) {
    // param 0 = size
    // local 1 = ptr, local 2 = end, local 3 = cur_bytes, local 4 = needed_pages
    let locals = vec![(4, ValType::I32)];
    let mut c = Vec::new();

    // ptr = (global.get 0 + 7) & -8
    c.push(op::GLOBAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(7, &mut c);
    c.push(op::I32_ADD);
    c.push(op::I32_CONST);
    encode_sleb128(-8, &mut c);
    c.push(op::I32_AND);
    c.push(op::LOCAL_TEE);
    encode_uleb128(1, &mut c);

    // end = ptr + size
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::I32_ADD);
    c.push(op::LOCAL_TEE);
    encode_uleb128(2, &mut c);

    // Guard unsigned overflow: if end < ptr => unreachable
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::I32_LT_U);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    c.push(op::UNREACHABLE);
    c.push(op::END);

    // cur_bytes = memory.size(0) << 16
    c.push(op::MEMORY_SIZE);
    c.push(0x00);
    c.push(op::I32_CONST);
    encode_sleb128(16, &mut c);
    c.push(op::I32_SHL);
    c.push(op::LOCAL_SET);
    encode_uleb128(3, &mut c);

    // if end > cur_bytes
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::I32_GT_U);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    // needed_pages = ((end - cur_bytes) + 65535) >> 16
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::I32_SUB);
    c.push(op::I32_CONST);
    encode_sleb128(65535, &mut c);
    c.push(op::I32_ADD);
    c.push(op::I32_CONST);
    encode_sleb128(16, &mut c);
    c.push(op::I32_SHR_U);
    c.push(op::LOCAL_SET);
    encode_uleb128(4, &mut c);
    // if memory.grow(needed_pages) == -1 => unreachable
    c.push(op::LOCAL_GET);
    encode_uleb128(4, &mut c);
    c.push(op::MEMORY_GROW);
    c.push(0x00);
    c.push(op::I32_CONST);
    encode_sleb128(-1, &mut c);
    c.push(op::I32_EQ);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    c.push(op::UNREACHABLE);
    c.push(op::END);
    c.push(op::END);

    // global.set 0 = end
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    c.push(op::GLOBAL_SET);
    encode_uleb128(0, &mut c);

    // return ptr
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::END);
    (locals, c)
}

/// `__trix_reset_heap()`: resets `__heap_ptr` to 16.
fn build_reset_heap_fn() -> (Vec<(u32, ValType)>, Vec<u8>) {
    let mut c = Vec::new();
    c.push(op::I32_CONST);
    encode_sleb128(16, &mut c);
    c.push(op::GLOBAL_SET);
    encode_uleb128(0, &mut c);
    c.push(op::END);
    (vec![], c)
}

/// `__trix_list_new(cap: i32) -> i32`: allocates 16B header `{ data_ptr@0, len=0@4, cap@8 }`.
fn build_list_new_fn(alloc_idx: u32) -> (Vec<(u32, ValType)>, Vec<u8>) {
    // param 0 = cap, local 1 = hdr, local 2 = data
    let locals = vec![(2, ValType::I32)];
    let mut c = Vec::new();

    // if cap < 0 { cap = 0 }
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    c.push(op::I32_LT_S);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(0, &mut c);
    c.push(op::END);

    // hdr = __trix_alloc(16)
    c.push(op::I32_CONST);
    encode_sleb128(16, &mut c);
    c.push(op::CALL);
    encode_uleb128(alloc_idx, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(1, &mut c);

    // if cap > 0 { data = __trix_alloc(cap << 3) } else { data = 0 }
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    c.push(op::I32_GT_S);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::CALL);
    encode_uleb128(alloc_idx, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(2, &mut c);
    c.push(op::ELSE);
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(2, &mut c);
    c.push(op::END);

    // hdr.data_ptr = data
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    emit_i32_store(&mut c, 0);

    // hdr.len = 0
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    emit_i32_store(&mut c, 4);

    // hdr.cap = cap
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_store(&mut c, 8);

    // return hdr
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::END);
    (locals, c)
}

/// `__trix_list_push(list_ptr: i32, val: f64)` with `cap * 2` growth (min 4).
fn build_list_push_fn(alloc_idx: u32) -> (Vec<(u32, ValType)>, Vec<u8>) {
    // param 0 = list_ptr, param 1 = val
    // local 2 = data_ptr, 3 = len, 4 = cap, 5 = new_cap, 6 = new_data, 7 = i
    let locals = vec![(6, ValType::I32)];
    let mut c = Vec::new();

    // data_ptr = list_ptr.data_ptr
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 0);
    c.push(op::LOCAL_SET);
    encode_uleb128(2, &mut c);

    // len = list_ptr.len
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 4);
    c.push(op::LOCAL_SET);
    encode_uleb128(3, &mut c);

    // cap = list_ptr.cap
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 8);
    c.push(op::LOCAL_SET);
    encode_uleb128(4, &mut c);

    // if len >= cap
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(4, &mut c);
    c.push(op::I32_GE_U);
    c.push(op::IF);
    c.push(BLOCK_VOID);

    // new_cap = if cap < 4 { 4 } else { cap << 1 }
    c.push(op::LOCAL_GET);
    encode_uleb128(4, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(4, &mut c);
    c.push(op::I32_LT_U);
    c.push(op::IF);
    c.push(ValType::I32.to_byte());
    c.push(op::I32_CONST);
    encode_sleb128(4, &mut c);
    c.push(op::ELSE);
    c.push(op::LOCAL_GET);
    encode_uleb128(4, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(1, &mut c);
    c.push(op::I32_SHL);
    c.push(op::END);
    c.push(op::LOCAL_TEE);
    encode_uleb128(5, &mut c);

    // new_data = __trix_alloc(new_cap << 3)
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::CALL);
    encode_uleb128(alloc_idx, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(6, &mut c);

    // copy i = 0..len
    c.push(op::I32_CONST);
    encode_sleb128(0, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(7, &mut c);
    c.push(op::BLOCK);
    c.push(BLOCK_VOID);
    c.push(op::LOOP);
    c.push(BLOCK_VOID);

    c.push(op::LOCAL_GET);
    encode_uleb128(7, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::I32_GE_U);
    c.push(op::BR_IF);
    encode_uleb128(1, &mut c);

    // new_data[i] = data_ptr[i]
    c.push(op::LOCAL_GET);
    encode_uleb128(6, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(7, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::I32_ADD);

    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(7, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::I32_ADD);
    emit_f64_load(&mut c, 0);
    emit_f64_store(&mut c, 0);

    // i = i + 1; br loop
    c.push(op::LOCAL_GET);
    encode_uleb128(7, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(1, &mut c);
    c.push(op::I32_ADD);
    c.push(op::LOCAL_SET);
    encode_uleb128(7, &mut c);
    c.push(op::BR);
    encode_uleb128(0, &mut c);

    c.push(op::END); // end loop
    c.push(op::END); // end block

    // Update header & local data_ptr
    c.push(op::LOCAL_GET);
    encode_uleb128(6, &mut c);
    c.push(op::LOCAL_SET);
    encode_uleb128(2, &mut c);

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(6, &mut c);
    emit_i32_store(&mut c, 0);

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(5, &mut c);
    emit_i32_store(&mut c, 8);

    c.push(op::END); // end if len >= cap

    // data_ptr[len] = val
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::I32_ADD);
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    emit_f64_store(&mut c, 0);

    // list_ptr.len = len + 1
    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    c.push(op::LOCAL_GET);
    encode_uleb128(3, &mut c);
    c.push(op::I32_CONST);
    encode_sleb128(1, &mut c);
    c.push(op::I32_ADD);
    emit_i32_store(&mut c, 4);

    c.push(op::END);
    (locals, c)
}

/// Emits strict bounds check: `idx >= 0.0 && idx < f64(len) && idx == trunc(idx)`.
/// On failure calls `env.oob` and traps via `unreachable`.
fn emit_strict_index_check(c: &mut Vec<u8>, idx_local: u32, len_local: u32, oob_idx: u32) {
    // (idx >= 0.0) & (idx < f64.convert_i32_u(len)) & (idx == f64.trunc(idx))
    c.push(op::LOCAL_GET);
    encode_uleb128(idx_local, c);
    c.push(op::F64_CONST);
    encode_f64(0.0, c);
    c.push(op::F64_GE);

    c.push(op::LOCAL_GET);
    encode_uleb128(idx_local, c);
    c.push(op::LOCAL_GET);
    encode_uleb128(len_local, c);
    c.push(op::F64_CONVERT_I32_U);
    c.push(op::F64_LT);
    c.push(op::I32_AND);

    c.push(op::LOCAL_GET);
    encode_uleb128(idx_local, c);
    c.push(op::LOCAL_GET);
    encode_uleb128(idx_local, c);
    c.push(op::F64_TRUNC);
    c.push(op::F64_EQ);
    c.push(op::I32_AND);

    c.push(op::I32_EQZ);
    c.push(op::IF);
    c.push(BLOCK_VOID);
    c.push(op::CALL);
    encode_uleb128(oob_idx, c);
    c.push(op::UNREACHABLE);
    c.push(op::END);
}

/// `__trix_list_get(list_ptr: i32, idx: f64) -> f64`.
fn build_list_get_fn(oob_idx: u32) -> (Vec<(u32, ValType)>, Vec<u8>) {
    // param 0 = list_ptr, param 1 = idx, local 2 = len, local 3 = data_ptr
    let locals = vec![(2, ValType::I32)];
    let mut c = Vec::new();

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 4);
    c.push(op::LOCAL_SET);
    encode_uleb128(2, &mut c);

    emit_strict_index_check(&mut c, 1, 2, oob_idx);

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 0);
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::I32_TRUNC_F64_U);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::I32_ADD);
    emit_f64_load(&mut c, 0);
    c.push(op::END);
    (locals, c)
}

/// `__trix_list_set(list_ptr: i32, idx: f64, val: f64)`.
fn build_list_set_fn(oob_idx: u32) -> (Vec<(u32, ValType)>, Vec<u8>) {
    // param 0 = list_ptr, param 1 = idx, param 2 = val, local 3 = len
    let locals = vec![(1, ValType::I32)];
    let mut c = Vec::new();

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 4);
    c.push(op::LOCAL_SET);
    encode_uleb128(3, &mut c);

    emit_strict_index_check(&mut c, 1, 3, oob_idx);

    c.push(op::LOCAL_GET);
    encode_uleb128(0, &mut c);
    emit_i32_load(&mut c, 0);
    c.push(op::LOCAL_GET);
    encode_uleb128(1, &mut c);
    c.push(op::I32_TRUNC_F64_U);
    c.push(op::I32_CONST);
    encode_sleb128(3, &mut c);
    c.push(op::I32_SHL);
    c.push(op::I32_ADD);
    c.push(op::LOCAL_GET);
    encode_uleb128(2, &mut c);
    emit_f64_store(&mut c, 0);
    c.push(op::END);
    (locals, c)
}

fn build_bridge_preamble(
    uses_list: bool,
    sig_structs: &HashSet<String>,
    structs: &HashMap<String, StructLayout>,
) -> String {
    let mut out = String::from("let _wasmDepth = 0;\n");

    if uses_list {
        out.push_str(
            "\
function _wasmWriteList(arr) {
  const len = arr.length;
  const ptr = _wasmExports.__trix_list_new(len);
  const dv = new DataView(_wasmExports.memory.buffer);
  const dataPtr = dv.getUint32(ptr, true);
  dv.setInt32(ptr + 4, len, true);
  if (len > 0) {
    new Float64Array(_wasmExports.memory.buffer, dataPtr, len).set(arr);
  }
  return ptr;
}
function _wasmReadList(ptr) {
  const dv = new DataView(_wasmExports.memory.buffer);
  const dataPtr = dv.getUint32(ptr, true);
  const len = dv.getUint32(ptr + 4, true);
  return len > 0 ? Array.from(new Float64Array(_wasmExports.memory.buffer, dataPtr, len)) : [];
}
function _wasmSyncList(ptr, arr) {
  const dv = new DataView(_wasmExports.memory.buffer);
  const dataPtr = dv.getUint32(ptr, true);
  const len = dv.getUint32(ptr + 4, true);
  arr.length = len;
  if (len > 0) {
    const view = new Float64Array(_wasmExports.memory.buffer, dataPtr, len);
    for (let i = 0; i < len; i++) arr[i] = view[i];
  }
}\n",
        );
    }

    let mut names: Vec<&String> = sig_structs.iter().collect();
    names.sort();
    for sname in names {
        let layout = &structs[sname];
        out.push_str(&format!(
            "function _wasmWriteStruct_{sname}(obj) {{\n  const ptr = _wasmExports.__trix_alloc({});\n  const dv = new DataView(_wasmExports.memory.buffer);\n",
            layout.total_size
        ));
        for field in &layout.fields {
            match field.wasm_type {
                WasmType::Num => out.push_str(&format!(
                    "  dv.setFloat64(ptr + {}, obj.{}, true);\n",
                    field.offset, field.name
                )),
                WasmType::Bool => out.push_str(&format!(
                    "  dv.setInt32(ptr + {}, obj.{} ? 1 : 0, true);\n",
                    field.offset, field.name
                )),
                _ => unreachable!(),
            }
        }
        out.push_str("  return ptr;\n}\n");

        out.push_str(&format!(
            "function _wasmReadStruct_{sname}(ptr) {{\n  const dv = new DataView(_wasmExports.memory.buffer);\n  return {{\n"
        ));
        for field in &layout.fields {
            match field.wasm_type {
                WasmType::Num => out.push_str(&format!(
                    "    {}: dv.getFloat64(ptr + {}, true),\n",
                    field.name, field.offset
                )),
                WasmType::Bool => out.push_str(&format!(
                    "    {}: dv.getInt32(ptr + {}, true) !== 0,\n",
                    field.name, field.offset
                )),
                _ => unreachable!(),
            }
        }
        out.push_str("  };\n}\n");

        out.push_str(&format!(
            "function _wasmSyncStruct_{sname}(ptr, obj) {{\n  const dv = new DataView(_wasmExports.memory.buffer);\n"
        ));
        for field in &layout.fields {
            match field.wasm_type {
                WasmType::Num => out.push_str(&format!(
                    "  obj.{} = dv.getFloat64(ptr + {}, true);\n",
                    field.name, field.offset
                )),
                WasmType::Bool => out.push_str(&format!(
                    "  obj.{} = dv.getInt32(ptr + {}, true) !== 0;\n",
                    field.name, field.offset
                )),
                _ => unreachable!(),
            }
        }
        out.push_str("}\n");
    }

    out
}

fn build_fn_wrapper(f: &FnDef, sig: &FnSig) -> String {
    let param_names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    let params_decl = param_names.join(", ");
    let mut out = String::new();
    out.push_str(&format!("const _fn_{} = ({params_decl}) => {{\n", f.name));
    out.push_str("  _wasmDepth++;\n");
    out.push_str("  try {\n");

    let mut call_args = Vec::with_capacity(f.params.len());
    let mut sync_lines = Vec::new();
    let mut alias_checks = Vec::new();

    for (i, (pname, pty)) in param_names.iter().zip(sig.params.iter()).enumerate() {
        match pty {
            WasmType::ListNum => {
                let pv = format!("__trix_p_{i}");
                out.push_str(&format!("    const {pv} = _wasmWriteList({pname});\n"));
                call_args.push(pv.clone());
                sync_lines.push(format!("    _wasmSyncList({pv}, {pname});\n"));
                if sig.ret == WasmType::ListNum {
                    alias_checks.push((pv, *pname));
                }
            }
            WasmType::Struct(sname) => {
                let pv = format!("__trix_p_{i}");
                out.push_str(&format!(
                    "    const {pv} = _wasmWriteStruct_{sname}({pname});\n"
                ));
                call_args.push(pv.clone());
                sync_lines.push(format!(
                    "    _wasmSyncStruct_{sname}({pv}, {pname});\n"
                ));
                if sig.ret == *pty {
                    alias_checks.push((pv, *pname));
                }
            }
            WasmType::Num | WasmType::Bool => {
                call_args.push((*pname).to_string());
            }
        }
    }

    let args_str = call_args.join(", ");
    if sync_lines.is_empty() && !sig.ret.is_heap_ref() {
        match sig.ret {
            WasmType::Bool => {
                out.push_str(&format!(
                    "    return Boolean(_wasmExports.{}({args_str}));\n",
                    f.name
                ));
            }
            WasmType::Num => {
                out.push_str(&format!("    return _wasmExports.{}({args_str});\n", f.name));
            }
            _ => unreachable!(),
        }
    } else {
        out.push_str(&format!(
            "    const __trix_res = _wasmExports.{}({args_str});\n",
            f.name
        ));
        for line in sync_lines {
            out.push_str(&line);
        }
        for (pv, pname) in alias_checks {
            out.push_str(&format!("    if (__trix_res === {pv}) return {pname};\n"));
        }
        match &sig.ret {
            WasmType::Num => out.push_str("    return __trix_res;\n"),
            WasmType::Bool => out.push_str("    return Boolean(__trix_res);\n"),
            WasmType::ListNum => out.push_str("    return _wasmReadList(__trix_res);\n"),
            WasmType::Struct(sname) => {
                out.push_str(&format!("    return _wasmReadStruct_{sname}(__trix_res);\n"))
            }
        }
    }

    out.push_str("  } finally {\n");
    out.push_str("    if (--_wasmDepth === 0) _wasmExports.__trix_reset_heap();\n");
    out.push_str("  }\n");
    out.push_str("};\n");
    out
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
    structs: &'a HashMap<String, StructLayout>,
    fn_sigs: &'a HashMap<String, FnSig>,
    fn_indices: &'a HashMap<String, u32>,
    heap_helpers: Option<HeapHelpers>,
    /// Declared (non-parameter) local types in index order.
    declared_locals: Vec<ValType>,
    param_count: u32,
    /// Active name -> (local_idx, wasm_type).
    locals: HashMap<String, (u32, WasmType)>,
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
        structs: &'a HashMap<String, StructLayout>,
        fn_sigs: &'a HashMap<String, FnSig>,
        fn_indices: &'a HashMap<String, u32>,
        heap_helpers: Option<HeapHelpers>,
    ) -> Self {
        let sig = &fn_sigs[&func.name];
        let mut locals = HashMap::new();
        for (i, (p, wt)) in func.params.iter().zip(sig.params.iter()).enumerate() {
            locals.insert(p.name.clone(), (i as u32, wt.clone()));
        }
        Self {
            structs,
            fn_sigs,
            fn_indices,
            heap_helpers,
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
                    let wt = var_type_to_wasm(&decl.var_type, self.structs)
                        .ok_or_else(|| "tipo local não suportado em Wasm".to_string())?;
                    let vt = wt.to_val_type();
                    for name in &decl.names {
                        let idx = self.alloc_local(vt);
                        self.locals.insert(name.clone(), (idx, wt.clone()));
                        self.u32_ranges.remove(name);
                    }
                }
                Ok(())
            }
            Stmt::Attribute { target, value, .. } => {
                let (idx, target_ty) = self
                    .locals
                    .get(target)
                    .cloned()
                    .ok_or_else(|| format!("variável local '{target}' não encontrada"))?;
                self.emit_expr(value)?;
                if target_ty == WasmType::Num {
                    match self.infer_u32_range(value) {
                        Some(range) => {
                            self.u32_ranges.insert(target.clone(), range);
                        }
                        None => {
                            self.u32_ranges.remove(target);
                        }
                    }
                } else {
                    self.u32_ranges.remove(target);
                }
                self.code.push(op::LOCAL_SET);
                encode_uleb128(idx, &mut self.code);
                Ok(())
            }
            Stmt::AttributeIndex {
                target,
                index,
                value,
                ..
            } => {
                let helpers = self
                    .heap_helpers
                    .ok_or_else(|| "helpers de memória ausentes".to_string())?;
                let (list_idx, _) = self
                    .locals
                    .get(target)
                    .cloned()
                    .ok_or_else(|| format!("variável local '{target}' não encontrada"))?;
                self.code.push(op::LOCAL_GET);
                encode_uleb128(list_idx, &mut self.code);
                self.emit_expr(index)?;
                self.emit_expr(value)?;
                self.code.push(op::CALL);
                encode_uleb128(helpers.list_set, &mut self.code);
                Ok(())
            }
            Stmt::AttributePath {
                target,
                steps,
                value,
                ..
            } => {
                let (struct_idx, target_ty) = self
                    .locals
                    .get(target)
                    .cloned()
                    .ok_or_else(|| format!("variável local '{target}' não encontrada"))?;
                let WasmType::Struct(sname) = target_ty else {
                    return Err("attribute path em não-struct".to_string());
                };
                let [AccessStep::Field(fname)] = steps.as_slice() else {
                    return Err("attribute path não suportado em Wasm".to_string());
                };
                let layout = self
                    .structs
                    .get(&sname)
                    .ok_or_else(|| format!("struct '{sname}' sem layout"))?;
                let fidx = *layout
                    .field_map
                    .get(fname)
                    .ok_or_else(|| format!("campo '{fname}' não encontrado em '{sname}'"))?;
                let field = &layout.fields[fidx];
                self.code.push(op::LOCAL_GET);
                encode_uleb128(struct_idx, &mut self.code);
                self.emit_expr(value)?;
                match field.wasm_type {
                    WasmType::Num => emit_f64_store(&mut self.code, field.offset),
                    WasmType::Bool => emit_i32_store(&mut self.code, field.offset),
                    _ => unreachable!(),
                }
                Ok(())
            }
            Stmt::Call {
                module,
                action,
                args,
                ..
            } if module == "list" && action == "push" && args.len() == 2 => {
                let helpers = self
                    .heap_helpers
                    .ok_or_else(|| "helpers de memória ausentes".to_string())?;
                let (CallArg::Expr(list_expr), CallArg::Expr(val_expr)) = (&args[0], &args[1])
                else {
                    return Err("argumento inválido em list:push".to_string());
                };
                self.emit_expr(list_expr)?;
                self.emit_expr(val_expr)?;
                self.code.push(op::CALL);
                encode_uleb128(helpers.list_push, &mut self.code);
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
                let prev = self.locals.insert(var.clone(), (var_idx, WasmType::Num));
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
            Stmt::For {
                var,
                source: ForSource::Iterable(iterable),
                body,
                ..
            } => {
                // Evaluate list pointer ONCE into a fresh local.
                let list_ptr_idx = self.alloc_local(ValType::I32);
                let i_idx = self.alloc_local(ValType::I32);
                let elem_idx = self.alloc_local(ValType::F64);

                self.emit_expr(iterable)?;
                self.code.push(op::LOCAL_SET);
                encode_uleb128(list_ptr_idx, &mut self.code);

                // i = 0
                self.code.push(op::I32_CONST);
                encode_sleb128(0, &mut self.code);
                self.code.push(op::LOCAL_SET);
                encode_uleb128(i_idx, &mut self.code);

                let mut mutated = HashSet::new();
                collect_assigned_vars(body, &mut mutated);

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

                // Re-read len from header each iteration (safe even if list:push happens inside loop).
                self.code.push(op::LOCAL_GET);
                encode_uleb128(i_idx, &mut self.code);
                self.code.push(op::LOCAL_GET);
                encode_uleb128(list_ptr_idx, &mut self.code);
                emit_i32_load(&mut self.code, 4);
                self.code.push(op::I32_GE_U);
                self.code.push(op::BR_IF);
                encode_uleb128(self.control_depth - break_depth, &mut self.code);

                // Re-read data_ptr from header each iteration (safe across realloc / memory.grow).
                self.code.push(op::LOCAL_GET);
                encode_uleb128(list_ptr_idx, &mut self.code);
                emit_i32_load(&mut self.code, 0);
                self.code.push(op::LOCAL_GET);
                encode_uleb128(i_idx, &mut self.code);
                self.code.push(op::I32_CONST);
                encode_sleb128(3, &mut self.code);
                self.code.push(op::I32_SHL);
                self.code.push(op::I32_ADD);
                emit_f64_load(&mut self.code, 0);
                self.code.push(op::LOCAL_SET);
                encode_uleb128(elem_idx, &mut self.code);

                // block $cont (so `continue` always runs `i = i + 1`)
                self.code.push(op::BLOCK);
                self.code.push(BLOCK_VOID);
                self.control_depth += 1;
                let continue_depth = self.control_depth;

                for name in &mutated {
                    self.u32_ranges.remove(name);
                }
                let saved_ranges = self.u32_ranges.clone();
                // List elements can be negative, fractional, NaN, or Infinity -> invalidate `var`!
                let prev_var_range = self.u32_ranges.remove(var);
                let prev = self.locals.insert(var.clone(), (elem_idx, WasmType::Num));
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

                // i = i + 1
                self.code.push(op::LOCAL_GET);
                encode_uleb128(i_idx, &mut self.code);
                self.code.push(op::I32_CONST);
                encode_sleb128(1, &mut self.code);
                self.code.push(op::I32_ADD);
                self.code.push(op::LOCAL_SET);
                encode_uleb128(i_idx, &mut self.code);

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
        let (idx, wt) = self
            .locals
            .get(var_name)
            .cloned()
            .ok_or_else(|| format!("variável local '{var_name}' não encontrada"))?;
        self.code.push(op::LOCAL_GET);
        encode_uleb128(idx, &mut self.code);
        self.emit_expr(value)?;
        let opcode = match (&wt, cmp) {
            (WasmType::Num, CompareOp::EqEq) => op::F64_EQ,
            (WasmType::Num, CompareOp::NotEq) => op::F64_NE,
            (WasmType::Num, CompareOp::Lt) => op::F64_LT,
            (WasmType::Num, CompareOp::LtEq) => op::F64_LE,
            (WasmType::Num, CompareOp::Gt) => op::F64_GT,
            (WasmType::Num, CompareOp::GtEq) => op::F64_GE,
            (WasmType::Bool, CompareOp::EqEq) => op::I32_EQ,
            (WasmType::Bool, CompareOp::NotEq) => op::I32_NE,
            _ => return Err("comparação distribuída inválida em Wasm".to_string()),
        };
        self.code.push(opcode);
        Ok(())
    }

    fn infer_expr_type(&self, expr: &Expr) -> WasmType {
        match &expr.kind {
            ExprKind::Number(_) => WasmType::Num,
            ExprKind::Bool(_) => WasmType::Bool,
            ExprKind::Ident(name) => self
                .locals
                .get(name)
                .map(|(_, wt)| wt.clone())
                .unwrap_or(WasmType::Num),
            ExprKind::Unary { op: UnaryOp::Neg, .. } => WasmType::Num,
            ExprKind::Unary { op: UnaryOp::Not, .. } => WasmType::Bool,
            ExprKind::Binary { op, .. } => match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => WasmType::Num,
                BinOp::EqEq
                | BinOp::NotEq
                | BinOp::Lt
                | BinOp::LtEq
                | BinOp::Gt
                | BinOp::GtEq
                | BinOp::Or
                | BinOp::And => WasmType::Bool,
            },
            ExprKind::FnCall { name, args } => {
                if args.is_empty() && self.structs.contains_key(name) {
                    return WasmType::Struct(name.clone());
                }
                self.fn_sigs
                    .get(name)
                    .map(|s| s.ret.clone())
                    .unwrap_or(WasmType::Num)
            }
            ExprKind::Call { .. } | ExprKind::Index { .. } => WasmType::Num,
            ExprKind::ListLit(_) => WasmType::ListNum,
            ExprKind::StructLit { name, .. } => WasmType::Struct(name.clone()),
            ExprKind::FieldAccess { target, field } => {
                if let WasmType::Struct(sname) = self.infer_expr_type(target) {
                    if let Some(layout) = self.structs.get(&sname) {
                        if let Some(&fidx) = layout.field_map.get(field) {
                            return layout.fields[fidx].wasm_type.clone();
                        }
                    }
                }
                WasmType::Num
            }
            _ => WasmType::Num,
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
                let opcode = match (&lhs_ty, bin_op) {
                    (WasmType::Bool, BinOp::EqEq) => op::I32_EQ,
                    (WasmType::Bool, BinOp::NotEq) => op::I32_NE,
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
                let opcode = match (&lhs_ty, bin_op) {
                    (_, BinOp::Add) => op::F64_ADD,
                    (_, BinOp::Sub) => op::F64_SUB,
                    (_, BinOp::Mul) => op::F64_MUL,
                    (_, BinOp::Div) => op::F64_DIV,
                    (WasmType::Bool, BinOp::EqEq) => op::I32_EQ,
                    (WasmType::Bool, BinOp::NotEq) => op::I32_NE,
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
                if args.is_empty() && self.structs.contains_key(name) {
                    return self.emit_struct_lit(name, &[]);
                }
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
            ExprKind::Call {
                module,
                action,
                args,
            } if module == "list" && action == "len" && args.len() == 1 => {
                let CallArg::Expr(list_expr) = &args[0] else {
                    return Err("argumento inválido em list:len".to_string());
                };
                self.emit_expr(list_expr)?;
                emit_i32_load(&mut self.code, 4);
                self.code.push(op::F64_CONVERT_I32_U);
                Ok(())
            }
            ExprKind::ListLit(elems) => {
                let helpers = self
                    .heap_helpers
                    .ok_or_else(|| "helpers de memória ausentes".to_string())?;
                let n = elems.len() as i32;
                let cap = n.max(4);
                let hdr_idx = self.alloc_local(ValType::I32);
                let data_idx = self.alloc_local(ValType::I32);

                self.code.push(op::I32_CONST);
                encode_sleb128(cap, &mut self.code);
                self.code.push(op::CALL);
                encode_uleb128(helpers.list_new, &mut self.code);
                self.code.push(op::LOCAL_TEE);
                encode_uleb128(hdr_idx, &mut self.code);
                emit_i32_load(&mut self.code, 0);
                self.code.push(op::LOCAL_SET);
                encode_uleb128(data_idx, &mut self.code);

                for (i, elem) in elems.iter().enumerate() {
                    self.code.push(op::LOCAL_GET);
                    encode_uleb128(data_idx, &mut self.code);
                    self.emit_expr(elem)?;
                    emit_f64_store(&mut self.code, (i * 8) as u32);
                }

                // Store exact len = n at hdr + 4
                self.code.push(op::LOCAL_GET);
                encode_uleb128(hdr_idx, &mut self.code);
                self.code.push(op::I32_CONST);
                encode_sleb128(n, &mut self.code);
                emit_i32_store(&mut self.code, 4);

                self.code.push(op::LOCAL_GET);
                encode_uleb128(hdr_idx, &mut self.code);
                Ok(())
            }
            ExprKind::Index { target, index } => {
                let helpers = self
                    .heap_helpers
                    .ok_or_else(|| "helpers de memória ausentes".to_string())?;
                self.emit_expr(target)?;
                self.emit_expr(index)?;
                self.code.push(op::CALL);
                encode_uleb128(helpers.list_get, &mut self.code);
                Ok(())
            }
            ExprKind::StructLit { name, fields } => self.emit_struct_lit(name, fields),
            ExprKind::FieldAccess { target, field } => {
                let target_ty = self.infer_expr_type(target);
                let WasmType::Struct(sname) = target_ty else {
                    return Err("acesso a campo em não-struct".to_string());
                };
                let layout = self
                    .structs
                    .get(&sname)
                    .ok_or_else(|| format!("struct '{sname}' sem layout"))?;
                let fidx = *layout
                    .field_map
                    .get(field)
                    .ok_or_else(|| format!("campo '{field}' não encontrado em '{sname}'"))?;
                let fl = &layout.fields[fidx];
                self.emit_expr(target)?;
                match fl.wasm_type {
                    WasmType::Num => emit_f64_load(&mut self.code, fl.offset),
                    WasmType::Bool => emit_i32_load(&mut self.code, fl.offset),
                    _ => unreachable!(),
                }
                Ok(())
            }
            other => Err(format!("expressão não suportada em Wasm: {other:?}")),
        }
    }

    fn emit_struct_lit(&mut self, name: &str, fields: &[(String, Expr)]) -> Result<(), String> {
        let helpers = self
            .heap_helpers
            .ok_or_else(|| "helpers de memória ausentes".to_string())?;
        let layout = self
            .structs
            .get(name)
            .ok_or_else(|| format!("struct '{name}' sem layout"))?;
        let ptr_idx = self.alloc_local(ValType::I32);

        self.code.push(op::I32_CONST);
        encode_sleb128(layout.total_size as i32, &mut self.code);
        self.code.push(op::CALL);
        encode_uleb128(helpers.alloc, &mut self.code);
        self.code.push(op::LOCAL_SET);
        encode_uleb128(ptr_idx, &mut self.code);

        let provided: HashMap<&str, &Expr> =
            fields.iter().map(|(k, v)| (k.as_str(), v)).collect();

        for field in &layout.fields {
            self.code.push(op::LOCAL_GET);
            encode_uleb128(ptr_idx, &mut self.code);
            if let Some(expr) = provided.get(field.name.as_str()) {
                self.emit_expr(expr)?;
            } else {
                match field.wasm_type {
                    WasmType::Num => {
                        self.code.push(op::F64_CONST);
                        encode_f64(0.0, &mut self.code);
                    }
                    WasmType::Bool => {
                        self.code.push(op::I32_CONST);
                        encode_sleb128(0, &mut self.code);
                    }
                    _ => unreachable!(),
                }
            }
            match field.wasm_type {
                WasmType::Num => emit_f64_store(&mut self.code, field.offset),
                WasmType::Bool => emit_i32_store(&mut self.code, field.offset),
                _ => unreachable!(),
            }
        }

        self.code.push(op::LOCAL_GET);
        encode_uleb128(ptr_idx, &mut self.code);
        Ok(())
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
