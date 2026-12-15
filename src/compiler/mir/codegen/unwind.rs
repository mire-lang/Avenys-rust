// The drop glue of an unwinding panic.
//
// A build that aborts on a panic has none of this: the process stops where
// the panic happened and nothing is released on the way out. A build that
// unwinds does: every scope that owns values registers what it owns when it
// opens, and a panic releases those values before the stack leaves the frames
// that hold them.
//
// The registration is a pair: the release of the scope, and the table of the
// slots the scope keeps its values in. The table is per function — the slots
// are the function's own — and the release of a scope reads the slots it
// owns, so it releases what the scope holds *now* and not what it held when
// it opened.

use crate::compiler::mir::{MirFunction, MirUnwindScope, Ownership};
use crate::parser::ast::DataType;
use crate::types::codegen::llvm_type_str;

/// The slots a function's scopes own, in the order the table holds them.
pub(crate) fn unwind_slots(func: &MirFunction) -> Vec<usize> {
    let mut slots: Vec<usize> = Vec::new();
    for scope in &func.unwind_scopes {
        for (slot, _) in &scope.locals {
            if !slots.contains(slot) {
                slots.push(*slot);
            }
        }
    }
    slots
}

/// The table of the slots, and the lines that fill it.
///
/// The table lives in the entry block: the slots are the function's own, and
/// they are the same in every call of it.
pub(crate) fn unwind_table_lines(
    table: &str,
    slots: &[usize],
    slot_names: &dyn Fn(usize) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    // The table exists even when no scope owns anything: the registration
    // names the table as the context of the release, and the release has to
    // have a context that is not nothing.
    lines.push(format!("{table} = alloca [{} x ptr]", slots.len()));
    for (index, slot) in slots.iter().enumerate() {
        let name = slot_names(*slot);
        lines.push(format!(
            "%unwind_slot_{index} = getelementptr [{} x ptr], ptr {table}, i64 0, i64 {index}",
            slots.len()
        ));
        lines.push(format!("store ptr {name}, ptr %unwind_slot_{index}"));
    }
    lines
}

/// The lines that empty the slots when the function opens.
///
/// A slot that was never written holds whatever the stack held, and a release
/// that reads it would free a pointer that was never a pointer. The slots are
/// emptied before the function does anything, so a release always finds a
/// value it may release or a null it may leave alone.
pub(crate) fn unwind_slot_init_lines(slots: &[usize], slot_names: &dyn Fn(usize) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    for slot in slots {
        let name = slot_names(*slot);
        lines.push(format!("store ptr null, ptr {name}"));
    }
    lines
}

/// The release of a scope: what the runtime calls when a panic travels
/// through it.
///
/// The release reads the slots of the scope out of the table and releases the
/// values they hold. The order is the order of the declaration, which is the
/// order the scope releases them in when it ends normally.
pub(crate) fn generate_unwind_thunk(
    func_name: &str,
    scope: &MirUnwindScope,
    slots: &[usize],
) -> String {
    let symbol = format!(
        "@fn_{}_unwind_{}",
        crate::compiler::mir::codegen::sanitize_fn_name(func_name),
        scope.id
    );
    let mut lines = Vec::new();
    lines.push(format!("define void {symbol}(ptr %ctx) {{"));
    let mut counter = 0usize;
    for (slot, ty) in scope.locals.iter() {
        let Some(table_index) = slots.iter().position(|candidate| candidate == slot) else {
            continue;
        };
        let value_ty = llvm_type_str(ty);
        let slot_ptr = format!("%u{counter}_slot");
        let slot_addr = format!("%u{counter}_addr");
        let value = format!("%u{counter}_value");
        counter += 1;
        lines.push(format!(
            "{slot_ptr} = getelementptr ptr, ptr %ctx, i64 {table_index}"
        ));
        lines.push(format!("{slot_addr} = load ptr, ptr {slot_ptr}"));
        lines.push(format!("{value} = load {value_ty}, ptr {slot_addr}"));
        emit_release(ty, &value, &mut lines, &mut counter);
    }
    lines.push("  ret void".to_string());
    lines.push("}".to_string());
    lines.join("\n")
}

/// Release a value of this type.
///
/// A box owns what it holds, so the payload goes first when the payload owns
/// something of its own: a string, a vector, a map or another box.
fn emit_release(ty: &DataType, value: &str, lines: &mut Vec<String>, counter: &mut usize) {
    match crate::compiler::mir::ownership_of(ty) {
        Ownership::ManagedString => {
            lines.push(format!("call void @rt_managed_free(ptr {value})"));
        }
        Ownership::List => {
            lines.push(format!("call void @rt_list_free(ptr {value})"));
        }
        Ownership::VectorOfStrings => {
            lines.push(format!("call void @rt_vecs_free_strings(ptr {value})"));
        }
        Ownership::Dict => {
            lines.push(format!("call void @rt_dict_free(ptr {value})"));
        }
        Ownership::Box => {
            if let DataType::Box { inner } = ty {
                let payload_ty = llvm_type_str(inner);
                *counter += 1;
                let payload = format!("%u{}_payload", counter);
                lines.push(format!("{payload} = load {payload_ty}, ptr {value}"));
                emit_release(inner, &payload, lines, counter);
            }
            lines.push(format!("call void @rt_free(ptr {value})"));
        }
        Ownership::Atomic => {
            lines.push(format!("call void @rt_atomic_release(ptr {value})"));
        }
        Ownership::Borrowed | Ownership::None => {}
    }
}
