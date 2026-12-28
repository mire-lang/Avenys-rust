use super::*;
use crate::canonical_fn_name;
use std::collections::{HashMap, HashSet};

use self::expr::{InstCompile, compile_inst};
use self::resolve::resolve_typed;
use self::types::llvm_type_str;
use self::wrapper::{collect_used_extern_wrappers, extern_crosses_by_value, generate_extern_wrapper};

use crate::avens::config::RuntimeTier;
use crate::avens::{collect_used_symbols, filter_runtime_decls};
use crate::types::ffi::c_type_str;

pub(crate) mod builtins;
pub(crate) mod expr;
pub(crate) mod ffi;
pub(crate) mod push_elide;
pub(crate) mod resolve;
pub(crate) mod types;
pub(crate) mod unwind;
pub(crate) mod validate;

pub(crate) use self::validate::find_first_undefined_call;
pub(crate) mod wrapper;

pub(crate) struct LlvmCtx<'a> {
    pub(crate) strings: Vec<String>,
    vars: HashMap<usize, String>,
    temp_types: HashMap<usize, String>,
    param_types: HashMap<String, String>,
    next_tmp: usize,
    next_extra: usize,
    next_string_id: usize,
    defined_fn_names: HashSet<String>,
    extern_fn_names: HashSet<String>,
    /// The parameter types of every function and extern the program has, so
    /// a call can hand the callee an argument of the width it expects.
    pub(crate) fn_param_types: HashMap<String, Vec<DataType>>,
    /// Maps extern function name -> its mire-wrapper LLVM name (e.g. "abs" -> "@fn_abs_wrapper").
    extern_wrapper_names: HashMap<String, String>,
    struct_types: &'a HashMap<String, Vec<(String, DataType)>>,
    pub(crate) _source_filename: String,
    /// Current function name being compiled, used for special handling (e.g., main)
    pub(crate) current_func_name: Option<String>,
    /// Emit the `rt_print_mem_stats()` call before `main` returns. Set at
    /// compile time by `MIRE_MEM_STATS=1`; normal builds keep a bare `ret`.
    pub(crate) mem_stats: bool,
    /// `vec::push` results that `push_elide` proved fit inside the capacity of
    /// the vector they append to. Those pushes lower without a capacity test.
    pub(crate) unchecked_pushes: HashSet<usize>,
    /// Dynamic-capacity proofs retain a null fallback so allocation failure
    /// cannot turn a proven in-capacity append into a null pointer write.
    pub(crate) null_checked_pushes: HashSet<usize>,
    /// Pushes whose vector length is proven to track a fresh-vector lifetime.
    /// The associated stack slot is promoted to SSA by LLVM, while the actual
    /// vector header remains updated for all observable reads.
    pub(crate) cached_push_lengths: HashMap<usize, String>,
    /// Per-allocation stack slots used by `cached_push_lengths`.
    cached_length_slots: HashMap<usize, String>,
    /// The table of the slots the scopes of the current function own.
    ///
    /// The table is what the release of a scope reads: it holds the address of
    /// every slot a scope may own, so a release finds the value the slot holds
    /// now.
    pub(crate) unwind_table: Option<String>,
    /// The releases of the scopes of the functions of the module.
    pub(crate) unwind_thunks: Vec<String>,
}

pub fn mir_to_llvm(program: &MirProgram) -> (String, Vec<(String, String)>) {
    mir_to_llvm_with_filename(program, "", RuntimeTier::Minimal)
}

/// Reallocation helper called by the inlined `vec::push` lowering.
pub(crate) const VEC_GROW_PUSH_I64: &str = "rt_vecs_grow_push_i64";

pub fn mir_to_llvm_with_filename(
    program: &MirProgram,
    source_filename: &str,
    _runtime_tier: RuntimeTier,
) -> (String, Vec<(String, String)>) {
    let mut extern_decls = Vec::new();
    let mut declared = std::collections::HashSet::new();
    for ext in &program.extern_functions {
        if !declared.insert(ext.name.clone()) {
            continue;
        }
        // The declaration is written the way C sees the function: a struct
        // that crosses by value is an aggregate, a callback is a pointer to a
        // function, and everything else keeps the width it has.
        let ret = if matches!(ext.return_type, DataType::None) {
            "void".to_string()
        } else {
            c_type_str(&ext.return_type, &program.struct_types)
        };
        let params: Vec<String> = ext
            .params
            .iter()
            .map(|param| c_type_str(param, &program.struct_types))
            .collect();
        let sig = params.join(", ");
        // rt_alloc is malloc-like: each successful call returns a fresh block.
        // Keep the allocator's no-alias contract even when it arrives through
        // a source-level `extern fn` declaration, so LLVM can optimize accesses
        // to independent allocations.
        let ret = if ext.name == "rt_alloc" {
            format!("noalias {ret}")
        } else {
            ret
        };
        extern_decls.push(format!("declare {} @{}({})", ret, ext.name, sig));
    }
    // `vec::push` is lowered inline, so nothing in the program's extern list
    // mentions the reallocation helper it calls. Declare it here; without this
    // the module fails to parse with "use of undefined value" the first time
    // a program pushes into a vector.
    if !declared.contains(VEC_GROW_PUSH_I64) {
        declared.insert(VEC_GROW_PUSH_I64.to_string());
        extern_decls.push(format!("declare ptr @{}(ptr, i64)", VEC_GROW_PUSH_I64));
    }

    let mut function_irs = Vec::new();
    let mut defined_fn_names = std::collections::HashSet::new();
    let mut extern_fn_names = std::collections::HashSet::new();
    let mut fn_param_types: HashMap<String, Vec<DataType>> = HashMap::new();
    for func in &program.functions {
        defined_fn_names.insert(func.name.clone());
        fn_param_types.insert(
            func.name.clone(),
            func.params.iter().map(|p| p.data_type.clone()).collect(),
        );
    }
    for ext in &program.extern_functions {
        extern_fn_names.insert(ext.name.clone());
        fn_param_types.insert(ext.name.clone(), ext.params.clone());
    }
    let used_extern_wrappers = collect_used_extern_wrappers(program, &extern_fn_names);
    // A function of C that crosses the boundary by value is reached through
    // its wrapper: the wrapper is what reads the fields of a struct and hands
    // them over one by one.
    let mut used_extern_wrappers: Vec<String> = used_extern_wrappers.into_iter().collect();
    for ext in &program.extern_functions {
        if extern_crosses_by_value(ext, &program.struct_types) {
            used_extern_wrappers.push(ext.name.clone());
        }
    }
    // HashSet iteration order is randomised per process. Emitting wrappers in
    // that order made otherwise identical builds place their functions at
    // different addresses, which is visible in benchmarks and makes build
    // output non-reproducible. Sort so two runs of the compiler produce the
    // same module.
    used_extern_wrappers.sort();
    used_extern_wrappers.dedup();
    let extern_wrapper_names: HashMap<String, String> = used_extern_wrappers
        .iter()
        .map(|name| {
            (
                name.clone(),
                format!("@fn_{}_wrapper", sanitize_fn_name(name)),
            )
        })
        .collect();
    let mut ctx = LlvmCtx {
        strings: Vec::new(),
        vars: HashMap::new(),
        temp_types: HashMap::new(),
        param_types: HashMap::new(),
        next_tmp: 0,
        next_extra: 0,
        next_string_id: 0,
        defined_fn_names,
        extern_fn_names,
        fn_param_types,
        extern_wrapper_names,
        struct_types: &program.struct_types,
        _source_filename: source_filename.to_string(),
        current_func_name: None,
        mem_stats: std::env::var_os("MIRE_MEM_STATS").is_some(),
        unchecked_pushes: HashSet::new(),
        null_checked_pushes: HashSet::new(),
        cached_push_lengths: HashMap::new(),
        cached_length_slots: HashMap::new(),
        unwind_table: None,
        unwind_thunks: Vec::new(),
    };

    for func in &program.functions {
        let func_ir = compile_function_to_llvm(func, &mut ctx);
        function_irs.push(func_ir);
    }
    // The releases of the scopes that own values. They are functions of their
    // own: the runtime calls them when a panic travels through a scope.
    function_irs.extend(ctx.unwind_thunks.drain(..));
    // Generate wrappers only for extern functions that are actually used as function values.
    let ext_by_name: HashMap<String, &MirExternFunction> = program
        .extern_functions
        .iter()
        .map(|ext| (ext.name.clone(), ext))
        .collect();
    for name in &used_extern_wrappers {
        if let Some(&ext) = ext_by_name.get(name) {
            function_irs.push(generate_extern_wrapper(ext, &program.struct_types));
        }
    }
    // The callbacks that cross the boundary: each one is a trampoline with
    // the signature C expects.
    for trampoline in &program.c_trampolines {
        function_irs.push(ffi::generate_c_trampoline(trampoline));
    }
    let strings = ctx.strings;

    let mut out = Vec::new();
    let target_triple = crate::avens::build_support::c_defs()
        .target
        .clone()
        .unwrap_or_else(|| "x86_64-unknown-linux-gnu".to_string());
    out.push(format!("target triple = \"{}\"", target_triple));
    out.push(String::new());
    out.extend(extern_decls);
    // Unified dependency collector: scan IR for used symbols and emit only the
    // declarations they need. The previous `full`-tier behavior of emitting
    // every declaration unconditionally linked symbols no program referenced;
    // measurement found no benefit over emitting only what is used.
    let used = collect_used_symbols(&out.join("\n"));
    out.extend(filter_runtime_decls(&used.runtime));
    // The jump of the catcher. `setjmp` may come back a second time, and the
    // value it answers then is not there — the attribute is what tells LLVM
    // that, so it does not build an answer out of the first one.
    if out.iter().any(|line| line.contains("@setjmp(")) {
        out.push(String::new());
        out.push("attributes #0 = { returns_twice }".to_string());
    }
    out.push(String::new());
    for (name, ty) in &program.globals {
        out.push(format!(
            "@{} = global {} zeroinitializer",
            name,
            llvm_type_str(ty)
        ));
    }
    out.push(String::new());
    out.extend(strings);
    out.extend(function_irs);

    (out.join("\n"), program.extern_libs.clone())
}

pub(crate) fn sanitize_fn_name(name: &str) -> String {
    let name = canonical_fn_name(name);
    name.split_once('[')
        .map(|(base, rest)| {
            // base = "Box", rest = "T].get" → "Box.get"
            if let Some((_, after_bracket)) = rest.split_once(']') {
                format!("{}{}", base, after_bracket)
            } else {
                base.to_string()
            }
        })
        .unwrap_or_else(|| name.to_string())
}

pub(crate) fn compile_function_to_llvm(func: &MirFunction, ctx: &mut LlvmCtx) -> String {
    let llvm_name = format!("@fn_{}", sanitize_fn_name(&func.name));
    let ret_type = if matches!(func.ret_type, DataType::None) {
        "void".to_string()
    } else {
        llvm_type_str(&func.ret_type)
    };
    let saved_vars = std::mem::take(&mut ctx.vars);
    let saved_temp_types = std::mem::take(&mut ctx.temp_types);
    let saved_next_tmp = ctx.next_tmp;
    let saved_next_extra = ctx.next_extra;
    let saved_func_name = std::mem::replace(&mut ctx.current_func_name, Some(func.name.clone()));

    let mut param_strs = Vec::new();
    ctx.param_types.clear();
    ctx.next_tmp = 0;
    ctx.next_extra = 0;
    let push_elisions = push_elide::elided_pushes(func);
    ctx.unchecked_pushes = push_elisions.unchecked;
    ctx.null_checked_pushes = push_elisions.null_checked;
    ctx.cached_push_lengths.clear();
    ctx.cached_length_slots.clear();
    let mut cached_roots: Vec<_> = push_elisions.cached_length.values().copied().collect();
    cached_roots.sort_unstable();
    cached_roots.dedup();
    for root in cached_roots {
        let slot = tmp_extra(ctx, "ptr");
        ctx.cached_length_slots.insert(root, slot);
    }
    for (push, root) in push_elisions.cached_length {
        if let Some(slot) = ctx.cached_length_slots.get(&root) {
            ctx.cached_push_lengths.insert(push, slot.clone());
        }
    }
    // Every mire function receives an implicit environment pointer as its first argument.
    param_strs.push("ptr %env_ptr".to_string());
    for p in &func.params {
        let ty = llvm_type_str(&p.data_type);
        let arg_n = format!("%arg_{}", p.name);
        ctx.param_types.insert(p.name.clone(), ty.clone());
        param_strs.push(format!("{} {}", ty, arg_n));
    }

    let mut parts = Vec::new();
    let noinline_attr = if func.noinline { " noinline" } else { "" };
    // Align every function entry. Function bodies are emitted one after
    // another, so without a fixed alignment the address of a later function
    // (and every loop inside it) depends on the exact size of all previous
    // ones: adding one instruction to an unrelated library function can move
    // the hot loop of `main` across a cache-line boundary and change a
    // benchmark by double digits with identical instruction counts. A fixed
    // entry alignment keeps that layout deterministic and gives hot loops a
    // predictable starting point.
    parts.push(format!(
        "define {} {}({}){} align 32 {{",
        ret_type,
        llvm_name,
        param_strs.join(", "),
        noinline_attr
    ));

    // The table of the slots the scopes of this function own, and the
    // releases that read it.
    //
    // The table lives in the entry block: the slots are the function's own,
    // and they are the same in every call of it.
    let unwind_slots = unwind::unwind_slots(func);
    let unwind_table_name = if func.unwind_scopes.is_empty() {
        None
    } else {
        Some(format!("%unwind_table_{}", sanitize_fn_name(&func.name)))
    };
    ctx.unwind_table = unwind_table_name.clone();

    // LLVM re-executes `alloca` at runtime, so allocas inside loops allocate
    // stack every iteration and are never freed until the function returns.
    // Hoist every alloca to the entry block so loop-local locals allocate once.
    let mut hoisted_allocas: Vec<String> = Vec::new();
    let mut cache_slots: Vec<_> = ctx.cached_length_slots.values().collect();
    cache_slots.sort();
    for slot in cache_slots {
        hoisted_allocas.push(format!("  {} = alloca i64, align 8", slot));
    }
    for block in &func.blocks {
        for inst in &block.insts {
            if matches!(inst.op, MirOp::Alloca(_)) {
                match compile_inst(inst, ctx) {
                    InstCompile::Normal(lines) => {
                        for line in lines {
                            if !line.is_empty() {
                                hoisted_allocas.push(format!("  {}", line));
                            }
                        }
                    }
                    InstCompile::Split { .. } => {
                        // Alloca never splits.
                    }
                }
            }
        }
    }

    // The table of the slots, and the emptying of the slots themselves.
    if let Some(table) = &unwind_table_name {
        let slot_names = |slot: usize| {
            ctx.vars
                .get(&slot)
                .cloned()
                .unwrap_or_else(|| format!("%t{slot}"))
        };
        for line in unwind::unwind_table_lines(table, &unwind_slots, &slot_names) {
            hoisted_allocas.push(format!("  {}", line));
        }
        for line in unwind::unwind_slot_init_lines(&unwind_slots, &slot_names) {
            hoisted_allocas.push(format!("  {}", line));
        }
    }

    // The release of every scope that registered itself.
    for scope in &func.unwind_scopes {
        ctx.unwind_thunks.push(unwind::generate_unwind_thunk(
            &func.name,
            scope,
            &unwind_slots,
        ));
    }

    for block in &func.blocks {
        if block.id > 0 {
            parts.push(String::new());
        }
        parts.push(format!("bb_{}:", block.id));

        if block.id == 0 {
            parts.extend(hoisted_allocas.iter().cloned());
        }

        let mut bb_terminated = false;
        for inst in &block.insts {
            if matches!(inst.op, MirOp::Alloca(_)) {
                continue;
            }
            if bb_terminated {
                // Previous instruction split the block: start a new LLVM basic
                // block for the remaining MIR instructions of this MIR block.
                let split_bb = ctx.next_extra;
                ctx.next_extra += 1;
                parts.push(String::new());
                parts.push(format!("bb_split_{}:", split_bb));
                bb_terminated = false;
            }
            match compile_inst(inst, ctx) {
                InstCompile::Normal(lines) => {
                    for line in lines {
                        if !line.is_empty() {
                            parts.push(format!("  {}", line));
                        }
                    }
                    if let Some(root) = inst.result
                        && let Some(slot) = ctx.cached_length_slots.get(&root)
                    {
                        parts.push(format!("  store i64 0, ptr {}", slot));
                    }
                }
                InstCompile::Split {
                    before,
                    term,
                    successors,
                } => {
                    // Emit the fast-path checks and the conditional branch in
                    // the current block.
                    for line in before {
                        if !line.is_empty() {
                            parts.push(format!("  {}", line));
                        }
                    }
                    parts.push(format!("  {}", term));
                    // Emit each successor block as its own LLVM basic block.
                    for (i, (label, lines, succ_term)) in successors.into_iter().enumerate() {
                        if i > 0 {
                            parts.push(String::new());
                        }
                        parts.push(format!("{}:", label));
                        for line in lines {
                            if !line.is_empty() {
                                parts.push(format!("  {}", line));
                            }
                        }
                        // A successor with no terminator falls through to the
                        // following MIR instructions, so the current LLVM block
                        // is still open. Marking it terminated unconditionally
                        // used to swallow the MIR block terminator whenever the
                        // split instruction was the last one in the block, which
                        // emitted a function body with no `ret` and left the
                        // whole module unparseable.
                        let falls_through = succ_term.is_none();
                        if let Some(t) = succ_term {
                            parts.push(format!("  {}", t));
                        }
                        bb_terminated = !falls_through;
                    }
                }
            }
        }

        // Any block that is still unreachable after lowering/inlining represents a
        // fall-off-the-end path; emit a default return so control cannot fall through
        // into later blocks.
        if !bb_terminated {
            let term = if matches!(block.terminator, MirTerminator::Unreachable) {
                default_return_for_type(&ret_type)
            } else {
                compile_terminator(&block.terminator, ctx, &ret_type)
            };
            if !term.is_empty() {
                parts.push(format!("  {}", term));
            }
        }
    }

    parts.push("}".to_string());
    ctx.vars = saved_vars;
    ctx.temp_types = saved_temp_types;
    ctx.next_tmp = saved_next_tmp;
    ctx.next_extra = saved_next_extra;
    ctx.current_func_name = saved_func_name;
    ctx.param_types.clear();
    parts.join("\n")
}

fn tmp_extra(ctx: &mut LlvmCtx, _ty: &str) -> String {
    let id = ctx.next_extra;
    ctx.next_extra += 1;
    format!("%e{}", id)
}

fn tmp_result(ctx: &mut LlvmCtx, ty: &str, mir_id: Option<usize>) -> usize {
    const EXTRA_TMP_OFFSET: usize = 100_000;
    let id = mir_id.unwrap_or_else(|| {
        let eid = ctx.next_extra;
        ctx.next_extra += 1;
        EXTRA_TMP_OFFSET + eid
    });
    let name = format!("%t{}", id);
    ctx.vars.insert(id, name);
    ctx.temp_types.insert(id, ty.to_string());
    id
}

fn const_str(c: &MirConst, ctx: &mut LlvmCtx) -> String {
    match c {
        MirConst::Int(v) => format!("{}", v),
        MirConst::Float(v) => {
            let bits = v.to_bits();
            format!("{:#x}", bits)
        }
        MirConst::Bool(v) => if *v { "1" } else { "0" }.to_string(),
        MirConst::Char(c) => format!("{}", *c as u32),
        MirConst::Str(s) => {
            let id = ctx.next_string_id;
            ctx.next_string_id += 1;
            let escaped = s
                .chars()
                .flat_map(|c| match c {
                    '\\' => "\\\\".chars().collect(),
                    '\n' => "\\0A".chars().collect(),
                    '\r' => "\\0D".chars().collect(),
                    '\t' => "\\09".chars().collect(),
                    '"' => "\\22".chars().collect(),
                    '\0' => "\\00".chars().collect(),
                    c if c.is_ascii_graphic() || c == ' ' => vec![c],
                    _ => {
                        let mut buf = [0u8; 4];
                        c.encode_utf8(&mut buf)
                            .bytes()
                            .flat_map(|b| format!("\\{:02X}", b).chars().collect::<Vec<char>>())
                            .collect()
                    }
                })
                .collect::<String>();
            let len = s.len() + 1;
            ctx.strings.push(format!(
                "@.str_{} = private unnamed_addr constant [{} x i8] c\"{}\\00\"",
                id, len, escaped
            ));
            format!("@.str_{}", id)
        }
        MirConst::None => "0".to_string(),
        MirConst::Struct { .. } => "zeroinitializer".to_string(),
        MirConst::Zero { .. } => "zeroinitializer".to_string(),
    }
}

fn default_return_for_type(ret_type: &str) -> String {
    match ret_type {
        "void" => "ret void".to_string(),
        "ptr" => "ret ptr null".to_string(),
        "double" => "ret double 0.0".to_string(),
        "float" => "ret float 0.0".to_string(),
        "i1" => "ret i1 0".to_string(),
        // An aggregate has no literal zero: the empty value of `{ i1, i64 }`
        // is the zero-initialized aggregate, and `ret { i1, i64 } 0` is not a
        // value LLVM accepts.
        ty if ty.starts_with('{') || ty.starts_with('[') => {
            format!("ret {} zeroinitializer", ty)
        }
        _ => format!("ret {} 0", ret_type),
    }
}

fn compile_terminator(term: &MirTerminator, ctx: &mut LlvmCtx, ret_type: &str) -> String {
    match term {
        MirTerminator::Br(target) => {
            format!("br label %bb_{}", target)
        }
        MirTerminator::BrCond(cond, t, f) => {
            let (c, _) = resolve_typed(cond, ctx);
            format!("br i1 {}, label %bb_{}, label %bb_{}", c, t, f)
        }
        MirTerminator::Ret(Some(val)) => {
            if matches!(val, &MirValue::Const(MirConst::None)) {
                return default_return_for_type(ret_type);
            }
            let (v, t) = resolve_typed(val, ctx);
            let fname = ctx.current_func_name.as_deref().unwrap_or("unknown");
            if fname == "main" && ctx.mem_stats {
                format!("  call void @rt_print_mem_stats()\n  ret {} {}", t, v)
            } else {
                format!("ret {} {}", t, v)
            }
        }
        MirTerminator::Ret(None) => {
            let fname = ctx.current_func_name.as_deref().unwrap_or("unknown");
            if fname == "main" && ctx.mem_stats {
                format!("  call void @rt_print_mem_stats()\n  ret void")
            } else {
                "ret void".to_string()
            }
        }
        MirTerminator::Unreachable => "unreachable".to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod flush_order_tests {
    use super::mir_to_llvm;
    use crate::compiler::mir::{
        DataType, MirBlock, MirConst, MirFunction, MirInst, MirOp, MirProgram, MirTerminator,
        MirType, MirValue,
    };
    use std::collections::HashMap;

    /// Builds a one-function program whose body is a single call to `name` with
    /// one i64 constant argument, and returns the generated LLVM IR.
    fn ir_for_call(name: &str) -> String {
        let program = MirProgram {
            functions: vec![MirFunction {
                name: "main".to_string(),
                params: Vec::new(),
                ret_type: DataType::None,
                body_hash: 0,
                noinline: false,
                unwind_scopes: Vec::new(),
                blocks: vec![MirBlock {
                    id: 0,
                    label: "entry".to_string(),
                    insts: vec![MirInst {
                        result: Some(0),
                        op: MirOp::Call(
                            MirValue::Global(name.to_string()),
                            vec![MirValue::Const(MirConst::Int(7))],
                            MirType {
                                data_type: DataType::I64,
                            },
                        ),
                        loc: (1, 1),
                    }],
                    terminator: MirTerminator::Ret(None),
                }],
            }],
            entry_point: Some("main".to_string()),
            extern_functions: Vec::new(),
            extern_libs: Vec::new(),
            struct_types: HashMap::new(),
            globals: HashMap::new(),
            c_trampolines: Vec::new(),
        };
        let (ir, _strings) = mir_to_llvm(&program);
        ir
    }

    /// Index of the first `needle` in `haystack`.
    fn at(haystack: &str, needle: &str) -> usize {
        haystack
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` missing from the generated IR"))
    }

    #[test]
    fn dasu_flushes_after_printing() {
        let ir = ir_for_call("dasu");
        let printf = at(&ir, "@printf");
        let flush = at(&ir, "@fflush");
        assert!(
            printf < flush,
            "dasu must printf before it flushes, otherwise the flush only pushes \
             out the previous line and this one waits in the buffer.\n{ir}"
        );
    }

    #[test]
    fn ireru_flushes_after_writing_the_prompt() {
        let ir = ir_for_call("ireru");
        let prompt = at(&ir, "@ireru");
        let flush = at(&ir, "@fflush");
        assert!(
            prompt < flush,
            "ireru must write the prompt before it flushes, otherwise the reader \
             is prompted by a flush that had nothing to send yet.\n{ir}"
        );
    }

    #[test]
    fn dasu_still_emits_exactly_one_flush_per_call() {
        // The fix moved the flush from the returned line into `extra`, which is
        // emitted first. A second flush would mean the sequence got emitted twice
        // rather than reordered.
        let ir = ir_for_call("dasu");
        assert_eq!(
            ir.matches("@fflush").count(),
            1,
            "one dasu call must produce one flush:\n{ir}"
        );
    }

    #[test]
    fn rt_alloc_extern_keeps_its_noalias_return_contract() {
        use crate::compiler::mir::MirExternFunction;

        let program = MirProgram {
            functions: Vec::new(),
            entry_point: None,
            extern_functions: vec![MirExternFunction {
                name: "rt_alloc".to_string(),
                lib_name: "c".to_string(),
                params: vec![DataType::I64],
                return_type: DataType::Function,
            }],
            extern_libs: Vec::new(),
            struct_types: HashMap::new(),
            globals: HashMap::new(),
            c_trampolines: Vec::new(),
        };
        let (ir, _) = mir_to_llvm(&program);
        assert!(ir.contains("declare noalias ptr @rt_alloc(i64)"), "{ir}");
    }
}
