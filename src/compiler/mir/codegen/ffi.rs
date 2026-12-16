//! The bridge between a callback of Mire and a function of C.
//!
//! C calls a callback through a plain function pointer, and a function
//! pointer carries nothing but an address: the trampoline is the bridge. It
//! has the signature C expects and calls the function of Mire behind it.

use super::sanitize_fn_name;
use crate::compiler::mir::MirCTrampoline;
use crate::parser::ast::DataType;
use crate::types::ffi::c_callback_type_str;

/// The trampoline of a callback, as LLVM sees it.
///
/// The callback of C has no environment: the trampoline calls the function of
/// Mire with an empty one, which is what a function of the program has. A
/// closure that captures something cannot cross the boundary this way: the
/// function pointer of C has nowhere to keep what it captured.
pub(crate) fn generate_c_trampoline(tramp: &MirCTrampoline) -> String {
    let param_tys: Vec<String> = tramp
        .params
        .iter()
        .map(c_callback_type_str)
        .collect();
    let sig: Vec<String> = param_tys
        .iter()
        .enumerate()
        .map(|(index, ty)| format!("{} %a{}", ty, index))
        .collect();
    let ret_ty = if matches!(tramp.return_type, DataType::None) {
        "void".to_string()
    } else {
        c_callback_type_str(&tramp.return_type)
    };
    let target = format!("@fn_{}", sanitize_fn_name(&tramp.target));
    // The function of Mire takes the environment pointer first; a callback
    // has no environment, so the pointer is null.
    let mut args = vec!["ptr null".to_string()];
    for (index, ty) in param_tys.iter().enumerate() {
        args.push(format!("{} %a{}", ty, index));
    }
    let mut lines = Vec::new();
    lines.push(format!(
        "define {} @{}({}) {{",
        ret_ty,
        tramp.symbol,
        sig.join(", ")
    ));
    lines.push("entry:".to_string());
    if ret_ty == "void" {
        lines.push(format!("  call void {}({})", target, args.join(", ")));
        lines.push("  ret void".to_string());
    } else {
        lines.push(format!(
            "  %r = call {} {}({})",
            ret_ty,
            target,
            args.join(", ")
        ));
        lines.push(format!("  ret {} %r", ret_ty));
    }
    lines.push("}".to_string());
    lines.join("\n")
}
