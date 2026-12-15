use super::sanitize_fn_name;
use crate::compiler::mir::{MirExternFunction, MirOp, MirProgram, MirValue};
use crate::parser::ast::DataType;
use crate::types::codegen::{llvm_type_str, render_struct_llvm_type};
use crate::types::ffi::{aggregate_size, by_value_fields, c_type_str};
use std::collections::{HashMap, HashSet};

/// Whether a function of C crosses the boundary by value.
///
/// It does when one of its arguments is a struct of numbers, or when its
/// answer is one: the wrapper is what reads the fields of the struct of Mire
/// and hands them over one by one.
pub(crate) fn extern_crosses_by_value(
    ext: &MirExternFunction,
    struct_types: &HashMap<String, Vec<(String, DataType)>>,
) -> bool {
    let an_argument = ext.params.iter().any(|param| {
        matches!(param, DataType::StructNamed(name) if by_value_fields(struct_types, name).is_some())
    });
    let the_answer = matches!(&ext.return_type, DataType::StructNamed(name) if by_value_fields(struct_types, name).is_some());
    an_argument || the_answer
}

pub(crate) fn collect_used_extern_wrappers(
    program: &MirProgram,
    extern_fn_names: &HashSet<String>,
) -> HashSet<String> {
    let mut used = HashSet::new();
    let mut visit_value = |v: &MirValue| match v {
        MirValue::Global(name) | MirValue::FunctionRef { name, .. }
            if extern_fn_names.contains(name) =>
        {
            used.insert(name.clone());
        }
        _ => {}
    };
    for func in &program.functions {
        for block in &func.blocks {
            for inst in &block.insts {
                match &inst.op {
                    MirOp::Call(callee, args, _) => {
                        visit_value(callee);
                        for arg in args {
                            visit_value(arg);
                        }
                    }
                    MirOp::Load(v, _)
                    | MirOp::Store(_, v)
                    | MirOp::Copy(v)
                    | MirOp::Add(v, _)
                    | MirOp::Sub(v, _)
                    | MirOp::Mul(v, _)
                    | MirOp::SDiv(v, _)
                    | MirOp::SRem(v, _)
                    | MirOp::Shl(v, _)
                    | MirOp::Shr(v, _)
                    | MirOp::And(v, _)
                    | MirOp::Or(v, _)
                    | MirOp::Xor(v, _)
                    | MirOp::BitAnd(v, _)
                    | MirOp::BitOr(v, _)
                    | MirOp::ICmp(_, v, _)
                    | MirOp::FCmp(_, v, _)
                    | MirOp::Gep(v, _, _)
                    | MirOp::PtrToInt(v, _)
                    | MirOp::IntToPtr(v, _)
                    | MirOp::BitCast(v, _)
                    | MirOp::ZExt(v, _)
                    | MirOp::SExt(v, _)
                    | MirOp::Trunc(v, _)
                    | MirOp::Sitofp(v, _)
                    | MirOp::Fptosi(v, _)
                    | MirOp::Fptrunc(v, _)
                    | MirOp::Fpext(v, _) => {
                        visit_value(v);
                        if let MirOp::Add(_, r)
                        | MirOp::Sub(_, r)
                        | MirOp::Mul(_, r)
                        | MirOp::SDiv(_, r)
                        | MirOp::SRem(_, r)
                        | MirOp::Shl(_, r)
                        | MirOp::Shr(_, r)
                        | MirOp::And(_, r)
                        | MirOp::Or(_, r)
                        | MirOp::Xor(_, r)
                        | MirOp::BitAnd(_, r)
                        | MirOp::BitOr(_, r)
                        | MirOp::ICmp(_, _, r)
                        | MirOp::FCmp(_, _, r)
                        | MirOp::Store(r, _) = &inst.op
                        {
                            visit_value(r);
                        }
                        if let MirOp::Gep(_, indices, _) = &inst.op {
                            for idx in indices {
                                visit_value(idx);
                            }
                        }
                    }
                    MirOp::Phi(pairs, _) => {
                        for (v, _) in pairs {
                            visit_value(v);
                        }
                    }
                    MirOp::Select(c, t, f) => {
                        visit_value(c);
                        visit_value(t);
                        visit_value(f);
                    }
                    MirOp::ExtractValue(agg, val, _) => {
                        visit_value(agg);
                        visit_value(val);
                    }
                    MirOp::InsertValue(agg, val, _) => {
                        visit_value(agg);
                        visit_value(val);
                    }
                    MirOp::Drop(_, _) => {}
                    MirOp::Concat(_) => {}
                    MirOp::Alloca(_) => {}
                    MirOp::UnwindPush { .. } | MirOp::UnwindPop | MirOp::UnwindPopAll { .. } => {}
                }
            }
        }
    }
    used
}

/// The wrapper of a function of C.
///
/// The wrapper is what the program calls: it takes the environment pointer
/// that every function of Mire carries, drops it, and calls the function of
/// C with the arguments it asked for.
///
/// A struct crosses the boundary by value: the wrapper reads the fields of
/// the object of Mire and hands them over one by one, and a struct that C
/// answers is written into a block of its own that the program owns.
pub(crate) fn generate_extern_wrapper(
    ext: &MirExternFunction,
    struct_types: &HashMap<String, Vec<(String, DataType)>>,
) -> String {
    let wrapper_name = format!("@fn_{}_wrapper", sanitize_fn_name(&ext.name));

    // The type of each argument, as C sees it and as Mire sees it, and the
    // fields of the struct it carries when it crosses by value.
    let mut c_param_tys: Vec<String> = Vec::new();
    let mut mire_param_tys: Vec<String> = Vec::new();
    let mut by_value: Vec<Option<&Vec<(String, DataType)>>> = Vec::new();
    for param in &ext.params {
        match param {
            DataType::StructNamed(type_name) => match by_value_fields(struct_types, type_name) {
                Some(fields) => {
                    c_param_tys.push(render_struct_llvm_type(fields));
                    // The struct of Mire lives on the heap: the wrapper reads
                    // the fields out of the block the argument points at.
                    mire_param_tys.push("ptr".to_string());
                    by_value.push(Some(fields));
                }
                None => {
                    // A struct that does not cross by value crosses as the
                    // address of the block that holds it.
                    c_param_tys.push("ptr".to_string());
                    mire_param_tys.push("ptr".to_string());
                    by_value.push(None);
                }
            },
            // A callback crosses as a plain function pointer: the call site
            // hands over the address of a trampoline.
            DataType::Closure { .. } | DataType::Function => {
                c_param_tys.push("ptr".to_string());
                mire_param_tys.push("ptr".to_string());
                by_value.push(None);
            }
            other => {
                c_param_tys.push(c_type_str(other, struct_types));
                mire_param_tys.push(llvm_type_str(other));
                by_value.push(None);
            }
        }
    }

    // The answer of C, and the answer of Mire.
    let return_fields = match &ext.return_type {
        DataType::StructNamed(type_name) => by_value_fields(struct_types, type_name),
        _ => None,
    };
    let c_ret_ty = match &ext.return_type {
        DataType::None => "void".to_string(),
        DataType::Closure { .. } | DataType::Function => "ptr".to_string(),
        other => c_type_str(other, struct_types),
    };
    let mire_ret_ty = match &ext.return_type {
        DataType::None => "void".to_string(),
        // The struct of C is copied into a block of its own, which the
        // program owns.
        DataType::StructNamed(_) => "ptr".to_string(),
        DataType::Closure { .. } | DataType::Function => "ptr".to_string(),
        other => llvm_type_str(other),
    };

    let param_names: Vec<String> = (0..ext.params.len())
        .map(|i| format!("%arg_{}", i))
        .collect();

    let mut lines = Vec::new();
    let sig_params = if param_names.is_empty() {
        "ptr %env_ptr".to_string()
    } else {
        let mire_params: Vec<String> = mire_param_tys
            .iter()
            .zip(param_names.iter())
            .map(|(t, n)| format!("{} {}", t, n))
            .collect();
        format!("ptr %env_ptr, {}", mire_params.join(", "))
    };
    lines.push(format!(
        "define {} {}({}) {{",
        mire_ret_ty, wrapper_name, sig_params
    ));

    // The value of each argument, as C sees it.
    let mut c_args: Vec<String> = Vec::new();
    for (index, param_name) in param_names.iter().enumerate() {
        match by_value.get(index).and_then(|layout| layout.as_ref()) {
            Some(fields) => {
                let struct_ty = render_struct_llvm_type(fields);
                // The fields are read one after the other, and each one is
                // added to the aggregate of the previous ones.
                let mut aggregate = "undef".to_string();
                for (field_index, (_, field_type)) in fields.iter().enumerate() {
                    let field_ty = llvm_type_str(field_type);
                    let ptr = format!("%f{}_{}_ptr", index, field_index);
                    let value = format!("%f{}_{}_v", index, field_index);
                    lines.push(format!(
                        "  {} = getelementptr inbounds {}, ptr {}, i32 0, i32 {}",
                        ptr, struct_ty, param_name, field_index
                    ));
                    lines.push(format!("  {} = load {}, ptr {}", value, field_ty, ptr));
                    let next = format!("%agg{}_{}", index, field_index);
                    lines.push(format!(
                        "  {} = insertvalue {} {}, {} {}, {}",
                        next, struct_ty, aggregate, field_ty, value, field_index
                    ));
                    aggregate = next;
                }
                c_args.push(format!("{} {}", struct_ty, aggregate));
            }
            None => {
                let c_ty = c_param_tys.get(index).cloned().unwrap_or_default();
                c_args.push(format!("{} {}", c_ty, param_name));
            }
        }
    }

    match return_fields {
        Some(fields) => {
            let struct_ty = render_struct_llvm_type(fields);
            let size = aggregate_size(fields);
            lines.push(format!(
                "  %c_ret = call {} @{}({})",
                c_ret_ty,
                ext.name,
                c_args.join(", ")
            ));
            lines.push(format!("  %c_block = call ptr @rt_alloc(i64 {})", size));
            for (field_index, (_, field_type)) in fields.iter().enumerate() {
                let field_ty = llvm_type_str(field_type);
                let ptr = format!("%cr{}_ptr", field_index);
                let value = format!("%cr{}_v", field_index);
                lines.push(format!(
                    "  {} = getelementptr inbounds {}, ptr %c_block, i32 0, i32 {}",
                    ptr, struct_ty, field_index
                ));
                lines.push(format!(
                    "  {} = extractvalue {} %c_ret, {}",
                    value, struct_ty, field_index
                ));
                lines.push(format!("  store {} {}, ptr {}", field_ty, value, ptr));
            }
            lines.push("  ret ptr %c_block".to_string());
        }
        None => {
            if c_ret_ty == "void" {
                lines.push(format!(
                    "  call void @{}({})",
                    ext.name,
                    c_args.join(", ")
                ));
                lines.push("  ret void".to_string());
            } else {
                lines.push(format!(
                    "  %r = call {} @{}({})",
                    c_ret_ty,
                    ext.name,
                    c_args.join(", ")
                ));
                lines.push(format!("  ret {} %r", mire_ret_ty));
            }
        }
    }
    lines.push("}".to_string());
    lines.join("\n")
}
