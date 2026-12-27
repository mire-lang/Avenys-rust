use super::resolve::resolve_typed;
use super::types::llvm_type_str;
use super::{LlvmCtx, tmp_extra, tmp_result};
use crate::compiler::mir::{MirInst, MirOp, MirValue};

/// The symbol a builtin call lowers to, unless the program defines the
/// name itself.
///
/// A function the program defines wins over the compiler's built-in. The
/// built-ins below name the symbols the runtime defines, and the standard
/// library now defines those same names in Mire (`cpu.count`,
/// `random.fill`, `mem.process`, ...): a program that calls `cpu.count`
/// means the function it wrote, not the symbol the runtime happens to
/// export.
pub(crate) fn builtin_pal_target(name: &str, ctx: &LlvmCtx) -> Option<&'static str> {
    if ctx.defined_fn_names.contains(name) {
        return None;
    }
    builtin_to_pal(name)
}

/// Maps a builtin function name to its runtime callee name.
pub(crate) fn builtin_to_pal(name: &str) -> Option<&'static str> {
    match name {
        // Math
        "abs" => Some("abs"),
        "round" => Some("rt_math_round"),
        "floor" => Some("rt_math_floor"),
        "ceil" => Some("rt_math_ceil"),
        // Stateless services (no handles, no structs)
        "time.now.ms" | "time.unix.ms" => Some("rt_time_now_ms"),
        "time.now.ns" => Some("rt_time_now_ns"),
        "cpu.count" => Some("rt_cpu_count"),
        "mem.total" => Some("rt_mem_total"),
        "mem.available" => Some("rt_mem_available"),
        "mem.process" => Some("rt_mem_process"),
        "random.fill" => Some("rt_random_fill"),
        // Memory (runtime-owned)
        "pal.alloc" => Some("rt_alloc"),
        "pal.free" => Some("rt_free"),
        // Safety / panic
        //
        // The platform layer lives in Mire, under `mire::aux::pal`, and a
        // macro that reaches for the panic hook names it by that path. The
        // short spelling is the one the module answers under when it keeps
        // the `pal` namespace, so both lower to the same runtime hook.
        "pal.assert.fail" | "mire.aux.pal.assert.fail" => Some("rt_panic"),
        "pal.panic.loc" | "mire.aux.pal.panic.loc" => Some("rt_panic_loc"),
        _ => None,
    }
}

pub(crate) fn compile_pal_builtin(
    inst: &MirInst,
    args: &[MirValue],
    pal_name: &str,
    ctx: &mut LlvmCtx,
    extra: &mut Vec<String>,
) -> String {
    let result_ty = match &inst.op {
        MirOp::Call(_, _, ty) => llvm_type_str(&ty.data_type),
        _ => "void".to_string(),
    };
    let expect_bool = result_ty == "i1";
    let pal_ret = if result_ty == "void" { "void" } else { "i64" };
    let result = if pal_ret == "void" {
        None
    } else {
        Some(tmp_result(ctx, pal_ret, inst.result))
    };
    let arg_strs: Vec<String> = args
        .iter()
        .map(|a| {
            let (v, t) = resolve_typed(a, ctx);
            format!("{} {}", t, v)
        })
        .collect();
    let call_line = match result {
        Some(r) => format!(
            "%t{} = call {} @{}({})",
            r,
            pal_ret,
            pal_name,
            arg_strs.join(", ")
        ),
        None => format!("call {} @{}({})", pal_ret, pal_name, arg_strs.join(", ")),
    };
    if expect_bool {
        let r = result.unwrap();
        let conv = tmp_extra(ctx, "i1");
        extra.push(call_line);
        extra.push(format!("{} = icmp ne i64 %t{}, 0", conv, r));
        if let Some(mir_id) = inst.result {
            ctx.vars.insert(mir_id, conv.clone());
            ctx.temp_types.insert(mir_id, "i1".to_string());
        }
        String::new()
    } else {
        call_line
    }
}

/// The declarations of the runtime symbols the compiler may emit.
///
/// These are the symbols of the C runtime: the managed allocator, the
/// string helpers, the collections, the safety checks and the machine
/// primitives the built-ins lower to. The platform layer is not here — it
/// is written in Mire, in `mire::pal`, and a program reaches it by loading
/// it.
pub(crate) fn runtime_extern_decls() -> Vec<String> {
    vec![
        // ── Runtime helpers ────────────────────────────────────────────
        "declare ptr @rt_get_args(i32, ptr)".to_string(),
        "declare ptr @rt_bool_to_string(i64)".to_string(),
        "declare ptr @rt_managed_from_cstr(ptr)".to_string(),
        "declare ptr @rt_managed_ensure_managed(ptr)".to_string(),
        "declare void @rt_managed_retain(ptr)".to_string(),
        "declare void @rt_managed_free(ptr)".to_string(),
        "declare void @free(ptr)".to_string(),
        "declare ptr @malloc(i64)".to_string(),
        "declare ptr @rt_f64_to_string(double)".to_string(),
        "declare ptr @rt_f32_to_string(float)".to_string(),
        "declare ptr @rt_i64_to_string(i64)".to_string(),
        "declare ptr @rt_i128_to_string(i128)".to_string(),
        "declare ptr @rt_u128_to_string(i128)".to_string(),
        "declare i32 @fflush(ptr)".to_string(),
        "declare i64 @abs(i64)".to_string(),
        "declare i64 @rt_math_round(double)".to_string(),
        "declare i64 @rt_math_floor(double)".to_string(),
        "declare i64 @rt_math_ceil(double)".to_string(),
        "declare ptr @ireru(ptr)".to_string(),
        // ── The machine ─────────────────────────────────────────────────
        // The primitives the built-ins lower to.
        "declare i64 @rt_time_now_ms()".to_string(),
        "declare i64 @rt_time_now_ns()".to_string(),
        "declare i64 @rt_time_monotonic_ns()".to_string(),
        "declare i64 @rt_cpu_time_ms()".to_string(),
        "declare i64 @rt_cpu_count()".to_string(),
        "declare i64 @rt_mem_total()".to_string(),
        "declare i64 @rt_mem_available()".to_string(),
        "declare i64 @rt_mem_process()".to_string(),
        "declare i1 @rt_random_fill(ptr, i64)".to_string(),
        // rt_alloc is a malloc-like allocator: every successful call returns
        // fresh storage that cannot alias an allocation still owned by the
        // caller. Preserve that contract in LLVM IR so the optimizer can
        // vectorize loops over independent allocations without weakening the
        // runtime's bounds or ownership checks.
        "declare noalias ptr @rt_alloc(i64)".to_string(),
        "declare void @rt_free(ptr)".to_string(),
        // ── Safety (spans) ────────────────────────────────────────────
        "declare void @rt_panic(ptr)".to_string(),
        "declare void @rt_panic_loc(ptr, i64, i64, ptr)".to_string(),
        "declare i64 @rt_div_i64(i64, i64, i64, i64, ptr)".to_string(),
        "declare i64 @rt_rem_i64(i64, i64, i64, i64, ptr)".to_string(),
        "declare void @rt_check_bounds_i64(i64, i64, i64, i64, ptr)".to_string(),
        // ── The unwinding ─────────────────────────────────────────────
        // The stack a panic unwinds through, and the catcher that may take
        // the panic back.
        "declare void @rt_set_panic_strategy(i64)".to_string(),
        "declare i64 @rt_panic_unwinding()".to_string(),
        "declare void @rt_unwind_push(ptr, ptr)".to_string(),
        "declare void @rt_unwind_pop()".to_string(),
        "declare void @rt_unwind_pop_n(i64)".to_string(),
        "declare i64 @rt_unwind_depth_now()".to_string(),
        "declare i64 @rt_unwind_run(ptr)".to_string(),
        "declare ptr @rt_catch_begin()".to_string(),
        "declare i64 @rt_catch_state()".to_string(),
        "declare ptr @rt_catch_end(i64)".to_string(),
        "declare void @rt_catch_close_top()".to_string(),
        // The jump of the catcher. The `setjmp` happens in the function that
        // holds the `catch` expression — the jump comes back to the frame
        // that called it — and the attribute is what tells LLVM that the
        // call may come back a second time, with an answer that is not
        // there. The attribute group is at the end of the module.
        "declare i32 @setjmp(ptr) #0".to_string(),
        "declare void @rt_panic_set_message(ptr)".to_string(),
        "declare ptr @rt_panic_message()".to_string(),
        // ── Result[T E] ──────────────────────────────────────────────
        "declare ptr @rt_result_ok_i64(i64)".to_string(),
        "declare ptr @rt_result_ok_str(ptr)".to_string(),
        "declare ptr @rt_result_ok_ptr(ptr)".to_string(),
        "declare ptr @rt_result_err_i64(i64)".to_string(),
        "declare ptr @rt_result_err_str(ptr)".to_string(),
        "declare ptr @rt_result_err_ptr(ptr)".to_string(),
        "declare i64 @rt_result_is_ok(ptr)".to_string(),
        "declare i64 @rt_result_is_err(ptr)".to_string(),
        "declare ptr @rt_result_err_payload(ptr)".to_string(),
        "declare i64 @rt_result_unwrap_i64(ptr, i64, i64, ptr)".to_string(),
        "declare ptr @rt_result_unwrap_str(ptr, i64, i64, ptr)".to_string(),
        "declare double @rt_result_unwrap_f64(ptr, i64, i64, ptr)".to_string(),
        "declare ptr @rt_result_unwrap_ptr(ptr, i64, i64, ptr)".to_string(),
        "declare ptr @rt_result_unwrap_err_str(ptr, i64, i64, ptr)".to_string(),
        "declare i64 @rt_result_unwrap_or_i64(ptr, i64)".to_string(),
        "declare ptr @rt_result_unwrap_or_str(ptr, ptr)".to_string(),
        "declare double @rt_result_unwrap_or_f64(ptr, double)".to_string(),
        "declare ptr @rt_result_unwrap_or_ptr(ptr, ptr)".to_string(),
        "declare void @rt_result_free(ptr)".to_string(),
        // ── Arr[T N] ─────────────────────────────────────────────────
        "declare i64 @rt_arr_len(ptr, i64)".to_string(),
        "declare i64 @rt_arr_first_i64(ptr, i64, i64, i64, ptr)".to_string(),
        "declare i64 @rt_arr_last_i64(ptr, i64, i64, i64, ptr)".to_string(),
        "declare i64 @rt_arr_contains_i64(ptr, i64, i64)".to_string(),
        "declare i64 @rt_arr_index_of_i64(ptr, i64, i64)".to_string(),
        "declare void @rt_arr_reverse_i64(ptr, i64)".to_string(),
        "declare ptr @rt_arr_join(ptr, i64, ptr)".to_string(),
        // ── Lists with spans ─────────────────────────────────────────
        "declare void @rt_list_free(ptr)".to_string(),
        "declare void @rt_dict_free(ptr)".to_string(),
        "declare i64 @rt_lists_first(ptr, i64, i64, ptr)".to_string(),
        "declare i64 @rt_lists_last(ptr, i64, i64, ptr)".to_string(),
        // ── Dicts ────────────────────────────────────────────────────
        "declare ptr @rt_dict_ensure(ptr)".to_string(),
        "declare i64 @rt_dict_len(ptr)".to_string(),
        "declare i64 @rt_dict_get_i64(ptr, i64, i64, ptr, i64)".to_string(),
        "declare ptr @rt_dict_set_i64(ptr, i64, i64, i64, ptr, i64)".to_string(),
        // Fast path for the common `map[str i64]` → i64 shape: a single
        // function does the whole probe (hash + bucket walk + key compare)
        // instead of the ~10-call generic path. Implemented in maps.c.
        "declare i64 @rt_maps_get_i64_fast(ptr, ptr)".to_string(),
        "declare i64 @rt_maps_get_i64_literal(ptr, ptr, i64)".to_string(),
        // `map.str i64` → i64 setter, flat single-call version of the dict set.
        "declare ptr @rt_maps_set_i64(ptr, ptr, i64)".to_string(),
        // Literal-prefix integer concatenation with a small-int cache
        // (0..9999) built into the runtime.
        "declare ptr @rt_string_concat_literal_i64(ptr, i64)".to_string(),
        "declare ptr @rt_string_append_literal_i64_owned(ptr, ptr, i64)".to_string(),
        "declare ptr @rt_dict_get_ptr(ptr, i64, i64, ptr, ptr)".to_string(),
        "declare ptr @rt_dict_set_ptr(ptr, i64, i64, i64, ptr, ptr)".to_string(),
        "declare i64 @rt_dict_has(ptr, i64, i64, ptr)".to_string(),
        "declare ptr @rt_dict_remove(ptr, i64, i64, ptr)".to_string(),
        "declare ptr @rt_dict_to_string(ptr)".to_string(),
        "declare ptr @rt_dict_keys(ptr)".to_string(),
        "declare ptr @rt_dict_values(ptr)".to_string(),
        "declare ptr @rt_dicts_set(ptr, ptr, ptr)".to_string(),
        "declare ptr @rt_dicts_get(ptr, ptr)".to_string(),
        // ── The threads ───────────────────────────────────────────────
        // A thread is the machine's, and the compiler is the one that puts
        // the pointer of a closure and the environment it captured together.
        "declare i64 @rt_thread_spawn_closure(ptr, ptr)".to_string(),
        "declare i64 @rt_thread_join(i64, ptr)".to_string(),
        // ── The atomic cells ──────────────────────────────────────────
        // A cell is a lock and a payload.
        "declare ptr @rt_atomic_new_i64(i64)".to_string(),
        "declare ptr @rt_atomic_new_f64(double)".to_string(),
        "declare i64 @rt_atomic_load_i64(ptr)".to_string(),
        "declare double @rt_atomic_load_f64(ptr)".to_string(),
        "declare void @rt_atomic_store_i64(ptr, i64)".to_string(),
        "declare void @rt_atomic_store_f64(ptr, double)".to_string(),
        // The cell is shared: the program may hold it in more than one place,
        // so it counts the holders and frees itself when the last one lets go.
        "declare void @rt_atomic_retain(ptr)".to_string(),
        "declare void @rt_atomic_release(ptr)".to_string(),
    ]
}
