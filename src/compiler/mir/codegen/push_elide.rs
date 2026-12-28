//! Elide the capacity check on `vec::push` calls that provably fit.
//!
//! `vec::with::capacity::i64(N)` allocates room for N elements. Every push is
//! lowered as `if len >= cap { grow } else { store; len += 1 }`, where `cap` is
//! read from the heap header. LLVM cannot remove that branch: the capacity
//! lives in memory that a growth call may rewrite, so even a loop that fills a
//! fresh vector with exactly N elements reloads and re-tests the capacity on
//! every push. On `alloc_pressure` (8 million iterations, 8 pushes each) the
//! branch is the whole difference between the Mire leg and a C loop that the
//! compiler can prove is in bounds: a hand-written C equivalent without the
//! check runs in 27 ms against 67 ms with it.
//!
//! This pass proves the check is dead for a given allocation site and returns
//! the push instructions that can then be lowered without it:
//!
//! 1. Find `vec::with::capacity::i64(<constant>)` calls (the allocation site).
//! 2. Follow the vector pointer through local allocas. Every use must be one
//!    of the vector operations below; anything that could leak the pointer
//!    (returning it, storing it in an aggregate, passing it to an unknown
//!    function) disqualifies the site.
//! 3. Bound how many times each push can execute. A push inside a loop is
//!    multiplied by the loop's trip count, which is recovered from the same
//!    induction variable pattern the MIR lowering emits for `while i < N`.
//!    Loops that also contain the allocation are skipped: each iteration gets
//!    a fresh vector, so they do not add pushes to one allocation's lifetime.
//! 4. If the total is at most the capacity, the pushes are safe to lower
//!    unchecked.
//!
//! The pass is conservative: any construct it cannot bound leaves the checked
//! lowering in place, so a failure to optimize never changes semantics.

use std::collections::{HashMap, HashSet};

use crate::compiler::mir::{
    MirBlock, MirCmp, MirConst, MirFunction, MirInst, MirOp, MirTerminator, MirValue,
};

/// Functions that allocate a vector with a known capacity.
const WITH_CAPACITY: &[&str] = &["vec.with.capacity.i64", "rt_vecs_with_capacity_i64"];

/// Push entry points. `vec.push.i64` is the stdlib wrapper the MIR still
/// carries at the call site; `rt_vecs_push_i64` is what the wrapper calls and
/// what the optimizer sometimes inlines into the caller.
const PUSHES: &[&str] = &["vec.push.i64", "rt_vecs_push_i64"];

/// Calls that may receive the vector pointer without it escaping the
/// function. Every one of them either reads the header or writes inside the
/// vector, and none of them retain the pointer or free the block.
const VECTOR_USERS: &[&str] = &[
    "vec.push.i64",
    "rt_vecs_push_i64",
    "vec.len",
    "rt_vecs_len",
    "vec.get.i64",
    "rt_vecs_get_i64",
    "vec.set.i64",
    "rt_vecs_set_i64",
    "vec.pop.i64",
    "rt_vecs_pop",
    "vec.first.i64",
    "rt_vecs_first",
    "vec.last.i64",
    "rt_vecs_last",
    "vec.sort",
    "rt_vecs_sort",
    "vec.clone",
    "rt_vecs_clone",
];

fn callee_name(value: &MirValue) -> Option<&str> {
    match value {
        MirValue::Global(name) => Some(name.as_str()),
        MirValue::FunctionRef { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

fn is_push(name: &str) -> bool {
    PUSHES.contains(&name)
}

/// Every temp id mentioned by an operation.
fn temps_used(op: &MirOp) -> Vec<usize> {
    let mut out = Vec::new();
    let mut add = |v: &MirValue| {
        if let MirValue::Temp(t) = v {
            out.push(*t);
        }
    };
    match op {
        MirOp::Alloca(_) => {}
        MirOp::Load(v, _) => add(v),
        MirOp::Store(v, dst) => {
            add(v);
            add(dst);
        }
        MirOp::Add(a, b)
        | MirOp::Sub(a, b)
        | MirOp::Mul(a, b)
        | MirOp::SDiv(a, b)
        | MirOp::SRem(a, b)
        | MirOp::Shl(a, b)
        | MirOp::Shr(a, b)
        | MirOp::And(a, b)
        | MirOp::Or(a, b)
        | MirOp::Xor(a, b)
        | MirOp::BitAnd(a, b)
        | MirOp::BitOr(a, b)
        | MirOp::ICmp(_, a, b)
        | MirOp::FCmp(_, a, b) => {
            add(a);
            add(b);
        }
        MirOp::Call(callee, args, _) => {
            if let MirValue::FunctionRef { env, .. } = callee {
                add(env);
            } else {
                add(callee);
            }
            for arg in args {
                add(arg);
            }
        }
        MirOp::Gep(base, indices, _) => {
            add(base);
            for index in indices {
                add(index);
            }
        }
        MirOp::PtrToInt(v, _)
        | MirOp::IntToPtr(v, _)
        | MirOp::BitCast(v, _)
        | MirOp::ZExt(v, _)
        | MirOp::SExt(v, _)
        | MirOp::Trunc(v, _)
        | MirOp::Sitofp(v, _)
        | MirOp::Fptosi(v, _)
        | MirOp::Fptrunc(v, _)
        | MirOp::Fpext(v, _)
        | MirOp::Copy(v)
        | MirOp::Drop(v, _) => add(v),
        MirOp::Phi(values, _) => {
            for (v, _) in values {
                add(v);
            }
        }
        MirOp::Select(a, b, c) => {
            add(a);
            add(b);
            add(c);
        }
        MirOp::ExtractValue(v, index, _) => {
            add(v);
            add(index);
        }
        MirOp::InsertValue(v, value, _) => {
            add(v);
            add(value);
        }
        MirOp::Concat(values) => {
            for v in values {
                add(v);
            }
        }
        // The registration of a scope names the scope, not a value.
        MirOp::UnwindPush { .. } | MirOp::UnwindPop | MirOp::UnwindPopAll { .. } => {}
    }
    out
}

/// Push result temps that are safe to lower without a capacity check.
pub(crate) struct PushElisions {
    pub unchecked: HashSet<usize>,
    pub null_checked: HashSet<usize>,
    /// Pushes in a canonical loop over a fresh, otherwise-unmodified vector.
    /// The map value is the allocation instruction that initializes a cached
    /// length slot. Codegen keeps that slot in SSA after LLVM's mem2reg pass,
    /// avoiding a heap load of `vec.len` on every iteration.
    pub cached_length: HashMap<usize, usize>,
}

pub(crate) fn elided_pushes(func: &MirFunction) -> PushElisions {
    let mut allocas = HashSet::new();
    for block in &func.blocks {
        for inst in &block.insts {
            if let (Some(result), MirOp::Alloca(_)) = (&inst.result, &inst.op) {
                allocas.insert(*result);
            }
        }
    }

    // Every allocation site in the function. A site is only analysed when the
    // vector it produces is the sole value a local alloca ever holds: if two
    // `with_capacity` calls store into the same variable, the pushes after the
    // second one are charged to both sites, and a site with the larger capacity
    // would wrongly vouch for pushes that belong to the smaller vector.
    let mut sites = Vec::new();
    for block in &func.blocks {
        for inst in &block.insts {
            let (Some(root), MirOp::Call(callee, args, _)) = (&inst.result, &inst.op) else {
                continue;
            };
            let Some(name) = callee_name(callee) else {
                continue;
            };
            if !WITH_CAPACITY.contains(&name) || args.len() != 1 {
                continue;
            }
            let capacity = match &args[0] {
                MirValue::Const(MirConst::Int(capacity))
                    if *capacity > 0 && *capacity <= 1 << 20 =>
                {
                    Capacity::Constant(*capacity)
                }
                MirValue::Temp(_) => Capacity::Dynamic(args[0].clone()),
                _ => continue,
            };
            sites.push((*root, capacity, block.id));
        }
    }
    let roots: HashSet<usize> = sites.iter().map(|(root, _, _)| *root).collect();

    // Which allocation sites store into which local alloca. A site is only
    // analysed when the alloca that carries its vector was never written by a
    // different site: otherwise the pushes after the next allocation are
    // charged to both, and the site with the larger capacity would wrongly
    // vouch for pushes that belong to the smaller vector.
    let mut writers: HashMap<usize, HashSet<usize>> = HashMap::new();
    for block in &func.blocks {
        for inst in &block.insts {
            let MirOp::Store(MirValue::Temp(destination), MirValue::Temp(value)) = &inst.op else {
                continue;
            };
            if roots.contains(value) {
                writers.entry(*destination).or_default().insert(*value);
            }
        }
    }

    let mut unchecked = HashSet::new();
    let mut null_checked = HashSet::new();
    for (root, capacity, alloc_block) in sites {
        let is_dynamic = matches!(capacity, Capacity::Dynamic(_));
        if let Some(pushes) = prove(func, root, &capacity, &allocas, &writers, alloc_block) {
            unchecked.extend(pushes.iter().copied());
            if is_dynamic {
                null_checked.extend(pushes);
            }
        }
    }
    let cached_length = cached_length_pushes(func, &allocas);
    PushElisions {
        unchecked,
        null_checked,
        cached_length,
    }
}

/// Proves that one push site is the only operation on a fresh vector in a
/// canonical unit-step loop. The cached count is initialized at the vector
/// allocation and updated by every push, including the allocation-failure
/// path. Vector headers are still written on every successful push, so reads
/// outside the loop observe the same length as before.
fn cached_length_pushes(func: &MirFunction, allocas: &HashSet<usize>) -> HashMap<usize, usize> {
    let cfg = ControlFlow::new(func);
    let loops = cfg.natural_loops();
    let dominators = cfg.dominators();
    let mut result = HashMap::new();

    for block in &func.blocks {
        for allocation in &block.insts {
            let (Some(root), MirOp::Call(callee, args, _)) = (allocation.result, &allocation.op)
            else {
                continue;
            };
            if callee_name(callee) != Some("rt_list_create")
                || !matches!(args.as_slice(), [MirValue::Const(MirConst::Int(cap)), MirValue::Const(MirConst::Int(8))] if *cap >= 4)
            {
                continue;
            }

            let mut temps = HashSet::from([root]);
            let mut carriers = HashSet::new();
            let mut push_sites = Vec::new();
            let mut vector_users = Vec::new();

            // Follow only pointer-preserving local stores, loads and pushes.
            // Every other operation that observes the pointer either has a
            // known non-escaping vector API or rejects this optimization.
            loop {
                let mut changed = false;
                for user_block in &func.blocks {
                    for (inst_index, inst) in user_block.insts.iter().enumerate() {
                        match &inst.op {
                            MirOp::Store(destination, value) => {
                                if matches!(value, MirValue::Const(MirConst::None)) {
                                    continue;
                                }
                                if let MirValue::Temp(value) = value
                                    && temps.contains(value)
                                {
                                    let MirValue::Temp(carrier) = destination else {
                                        return result;
                                    };
                                    if !allocas.contains(carrier) {
                                        return result;
                                    }
                                    changed |= carriers.insert(*carrier);
                                } else if let MirValue::Temp(carrier) = destination
                                    && carriers.contains(carrier)
                                    && !matches!(value, MirValue::Temp(value) if temps.contains(value))
                                {
                                    return result;
                                }
                                if let MirValue::Temp(destination) = destination
                                    && temps.contains(destination)
                                {
                                    return result;
                                }
                            }
                            MirOp::Load(MirValue::Temp(carrier), _) if carriers.contains(carrier) => {
                                let locally_null = user_block.insts[..inst_index]
                                    .iter()
                                    .rev()
                                    .find_map(|previous| match &previous.op {
                                        MirOp::Store(
                                            MirValue::Temp(stored),
                                            MirValue::Const(MirConst::None),
                                        ) if stored == carrier => Some(true),
                                        MirOp::Store(MirValue::Temp(stored), _)
                                            if stored == carrier =>
                                        {
                                            Some(false)
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or(false);
                                if !locally_null
                                    && let Some(value) = inst.result
                                {
                                    changed |= temps.insert(value);
                                }
                            }
                            MirOp::Load(MirValue::Temp(pointer), _) if temps.contains(pointer) => {
                                return result;
                            }
                            MirOp::Call(callee, args, _) => {
                                let carries_vector = args
                                    .iter()
                                    .any(|arg| matches!(arg, MirValue::Temp(value) if temps.contains(value)));
                                if !carries_vector {
                                    continue;
                                }
                                let Some(name) = callee_name(callee) else {
                                    return result;
                                };
                                if !VECTOR_USERS.contains(&name) {
                                    return result;
                                }
                                vector_users.push((user_block.id, name, inst.result));
                                if is_push(name) {
                                    let Some(push_result) = inst.result else {
                                        return result;
                                    };
                                    changed |= temps.insert(push_result);
                                    if !push_sites.contains(&(push_result, user_block.id)) {
                                        push_sites.push((push_result, user_block.id));
                                    }
                                }
                            }
                            MirOp::Copy(MirValue::Temp(value)) if temps.contains(value) => {
                                if let Some(copy) = inst.result {
                                    changed |= temps.insert(copy);
                                }
                            }
                            MirOp::Phi(values, _) => {
                                if values.iter().any(|(value, _)| {
                                    matches!(value, MirValue::Temp(value) if temps.contains(value))
                                }) {
                                    if let Some(phi) = inst.result {
                                        changed |= temps.insert(phi);
                                    }
                                }
                            }
                            MirOp::Drop(MirValue::Temp(value), _) if temps.contains(value) => {
                                vector_users.push((user_block.id, "drop", None));
                            }
                            _ if temps_used(&inst.op).iter().any(|value| temps.contains(value)) => {
                                return result;
                            }
                            _ => {}
                        }

                        if temps_used(&inst.op)
                            .iter()
                            .any(|value| carriers.contains(value))
                        {
                            let direct_load = matches!(&inst.op,
                                MirOp::Load(MirValue::Temp(carrier), _) if carriers.contains(carrier));
                            let direct_store = matches!(&inst.op,
                                MirOp::Store(MirValue::Temp(carrier), _) if carriers.contains(carrier));
                            if !direct_load && !direct_store {
                                return result;
                            }
                        }
                    }
                }
                if !changed {
                    break;
                }
            }

            if carriers.is_empty() || push_sites.len() != 1 {
                continue;
            }
            let (push_result, push_block_id) = push_sites[0];
            let matching: Vec<_> = loops
                .iter()
                .filter(|lp| lp.blocks.contains(&push_block_id) && !lp.blocks.contains(&block.id))
                .collect();
            if matching.len() != 1 {
                continue;
            }
            let lp = matching[0];
            if cfg.dynamic_unit_loop_limit(lp.header, &lp.blocks).is_none()
                || !dominators
                    .get(&lp.header)
                    .is_some_and(|set| set.contains(&block.id))
            {
                continue;
            }

            // The one push must be in the loop's sole body block, and it must
            // use the current value loaded from a local vector carrier.
            let body: Vec<_> = lp
                .blocks
                .iter()
                .copied()
                .filter(|id| *id != lp.header)
                .collect();
            if body.as_slice() != [push_block_id] {
                continue;
            }
            let Some(push_block) = func.blocks.iter().find(|block| block.id == push_block_id)
            else {
                continue;
            };
            let Some(push_index) = push_block
                .insts
                .iter()
                .position(|inst| inst.result == Some(push_result))
            else {
                continue;
            };
            let push_inst = push_block
                .insts
                .get(push_index);
            let Some(MirInst {
                op: MirOp::Call(_, args, _),
                ..
            }) = push_inst
            else {
                continue;
            };
            let Some(MirValue::Temp(vector_value)) = args.first() else {
                continue;
            };
            if !matches!(cfg.defs.get(vector_value).map(|inst| &inst.op),
                Some(MirOp::Load(MirValue::Temp(carrier), _)) if carriers.contains(carrier))
            {
                continue;
            }
            let Some(MirOp::Load(MirValue::Temp(vector_carrier), _)) =
                cfg.defs.get(vector_value).map(|inst| &inst.op)
            else {
                continue;
            };
            let vector_carrier = *vector_carrier;
            if !push_block.insts[push_index + 1..].iter().any(|inst| {
                matches!(
                    &inst.op,
                    MirOp::Store(MirValue::Temp(carrier), MirValue::Temp(value))
                        if *carrier == vector_carrier && *value == push_result
                )
            }) {
                continue;
            }
            // No other vector operation may run in the loop. Outside it,
            // users are allowed only when control cannot reach this loop
            // again without passing through the allocation site first.
            if vector_users.iter().any(|(user_block, name, _)| {
                if *user_block == push_block_id && is_push(name) {
                    return false;
                }
                if lp.blocks.contains(user_block) || *user_block == block.id {
                    return true;
                }
                cfg.reaches_without(*user_block, lp.header, block.id)
            }) {
                continue;
            }

            // A null store is harmless in the loop body when it implements
            // move semantics immediately before the push. Outside the loop it
            // must happen before the fresh allocation, or the cache would
            // describe a vector the carrier no longer holds.
            let allocation_index = block
                .insts
                .iter()
                .position(|inst| inst.result == Some(root));
            let nulls_vector_before_loop = carriers.iter().any(|carrier| {
                func.blocks.iter().any(|candidate| {
                    candidate.insts.iter().enumerate().any(|(index, inst)| {
                        if !matches!(
                            &inst.op,
                            MirOp::Store(
                                MirValue::Temp(stored),
                                MirValue::Const(MirConst::None)
                            ) if stored == carrier
                        ) || lp.blocks.contains(&candidate.id)
                        {
                            return false;
                        }
                        if candidate.id == block.id {
                            return allocation_index.is_some_and(|root_index| index > root_index);
                        }
                        cfg.reaches_without(candidate.id, lp.header, block.id)
                    })
                })
            });
            if nulls_vector_before_loop {
                continue;
            }
            result.insert(push_result, root);
        }
    }

    result
}

enum Capacity {
    Constant(i64),
    Dynamic(MirValue),
}

/// Returns the push instructions reachable from `root` when they provably fit
/// in `capacity`. `None` means "not proven", never "unsafe".
fn prove(
    func: &MirFunction,
    root: usize,
    capacity: &Capacity,
    allocas: &HashSet<usize>,
    writers: &HashMap<usize, HashSet<usize>>,
    alloc_block: usize,
) -> Option<Vec<usize>> {
    let mut temps: HashSet<usize> = HashSet::from([root]);
    let mut carriers: HashSet<usize> = HashSet::new();

    // Follow the vector through local allocas until the sets stop growing.
    loop {
        let mut changed = false;
        for block in &func.blocks {
            for inst in &block.insts {
                match &inst.op {
                    MirOp::Load(MirValue::Temp(address), _) => {
                        if carriers.contains(address) {
                            if let Some(result) = inst.result {
                                changed |= temps.insert(result);
                            }
                        } else if temps.contains(address) {
                            return None;
                        }
                    }
                    MirOp::Store(destination, value) => {
                        if let MirValue::Temp(t) = value {
                            if temps.contains(t) {
                                match destination {
                                    MirValue::Temp(alloca) if allocas.contains(alloca) => {
                                        changed |= carriers.insert(*alloca);
                                    }
                                    _ => return None,
                                }
                            }
                        }
                        if let MirValue::Temp(address) = destination {
                            if temps.contains(address) {
                                return None;
                            }
                        }
                    }
                    MirOp::Drop(MirValue::Temp(value), _) => {
                        if !temps.contains(value) && carriers.contains(value) {
                            return None;
                        }
                    }
                    MirOp::Call(callee, args, _) => {
                        if let MirValue::FunctionRef { env, .. } = callee {
                            if let MirValue::Temp(env_temp) = **env {
                                if temps.contains(&env_temp) {
                                    return None;
                                }
                            }
                        }
                        let carries = args
                            .iter()
                            .any(|arg| matches!(arg, MirValue::Temp(t) if temps.contains(t)));
                        if carries {
                            let name = callee_name(callee)?;
                            if !VECTOR_USERS.contains(&name) {
                                return None;
                            }
                            if is_push(name) {
                                if let Some(result) = inst.result {
                                    changed |= temps.insert(result);
                                }
                            }
                        }
                    }
                    MirOp::Copy(MirValue::Temp(value)) => {
                        if temps.contains(value) {
                            if let Some(result) = inst.result {
                                changed |= temps.insert(result);
                            }
                        }
                    }
                    MirOp::Phi(values, _) => {
                        if values
                            .iter()
                            .any(|(v, _)| matches!(v, MirValue::Temp(t) if temps.contains(t)))
                        {
                            if let Some(result) = inst.result {
                                changed |= temps.insert(result);
                            }
                        }
                    }
                    _ => {
                        if temps_used(&inst.op).iter().any(|t| temps.contains(t)) {
                            return None;
                        }
                    }
                }

                // A carrier alloca may only be read and written directly. If
                // its address is taken, passed to a call, or dropped as a
                // value, the vector escapes this function.
                if temps_used(&inst.op).iter().any(|t| carriers.contains(t)) {
                    let direct = matches!(&inst.op, MirOp::Load(MirValue::Temp(a), _) if carriers.contains(a))
                        || matches!(&inst.op, MirOp::Store(MirValue::Temp(a), _) if carriers.contains(a));
                    if !direct {
                        return None;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Every alloca that carries this vector must be written by this site and
    // no other allocation site.
    for carrier in &carriers {
        if let Some(written_by) = writers.get(carrier) {
            if written_by.iter().any(|other| *other != root) {
                return None;
            }
        }
    }

    let cfg = ControlFlow::new(func);
    let loops = cfg.natural_loops();

    // A loop that contains the allocation starts from a fresh vector each
    // iteration, so it does not multiply the pushes of a single allocation.
    // That is only true when the allocation block is the loop's body entry;
    // otherwise the allocation may be conditional and an older vector could be
    // pushed again on later iterations.
    for lp in &loops {
        if lp.blocks.contains(&alloc_block) && !cfg.is_body_entry(lp, alloc_block) {
            return None;
        }
    }

    if let Capacity::Dynamic(dynamic_capacity) = capacity {
        let dominators = cfg.dominators();
        let mut pushes = Vec::new();
        for block in &func.blocks {
            for inst in &block.insts {
                let MirOp::Call(callee, args, _) = &inst.op else {
                    continue;
                };
                let Some(name) = callee_name(callee) else {
                    continue;
                };
                if !is_push(name)
                    || !matches!(args.first(), Some(MirValue::Temp(vector)) if temps.contains(vector))
                {
                    continue;
                }
                if !dominators
                    .get(&block.id)
                    .is_some_and(|set| set.contains(&alloc_block))
                {
                    return None;
                }
                pushes.push((inst.result?, block.id));
            }
        }
        if pushes.len() != 1 {
            return None;
        }
        let (push_result, push_block) = pushes[0];
        let matching_loops: Vec<_> = loops
            .iter()
            .filter(|lp| lp.blocks.contains(&push_block) && !lp.blocks.contains(&alloc_block))
            .collect();
        if matching_loops.len() != 1 {
            return None;
        }
        let lp = matching_loops[0];
        let limit = cfg.dynamic_unit_loop_limit(lp.header, &lp.blocks)?;
        if cfg.symbolic_value(dynamic_capacity, &lp.blocks)?
            != cfg.symbolic_value(&limit, &lp.blocks)?
        {
            return None;
        }
        return Some(vec![push_result]);
    }

    let Capacity::Constant(capacity) = capacity else {
        return None;
    };

    let mut total: i64 = 0;
    let mut pushes = Vec::new();
    let dominators = cfg.dominators();
    for block in &func.blocks {
        for inst in &block.insts {
            let MirOp::Call(callee, args, _) = &inst.op else {
                continue;
            };
            let Some(name) = callee_name(callee) else {
                continue;
            };
            if !is_push(name) {
                continue;
            }
            let Some(MirValue::Temp(vector)) = args.first() else {
                continue;
            };
            if !temps.contains(vector) {
                continue;
            }
            // Every push must run on a path that has just created the vector.
            // Without this, a push in a loop header (before the allocation in
            // the body) would be charged to a vector left over from the
            // previous iteration and undercounted.
            if !dominators
                .get(&block.id)
                .is_some_and(|set| set.contains(&alloc_block))
            {
                return None;
            }

            let mut executions: i64 = 1;
            for lp in &loops {
                if !lp.blocks.contains(&block.id) {
                    continue;
                }
                if lp.blocks.contains(&alloc_block) {
                    continue;
                }
                let bound = lp.bound?;
                // The header runs once more than the body.
                let extra = if block.id == lp.header { 1 } else { 0 };
                executions = executions.saturating_mul(bound.saturating_add(extra));
            }
            total = total.saturating_add(executions);
            if total > *capacity {
                return None;
            }
            if let Some(result) = inst.result {
                pushes.push(result);
            }
        }
    }

    Some(pushes)
}

struct LoopInfo {
    header: usize,
    blocks: HashSet<usize>,
    /// Maximum number of body executions, when the shape is recognized.
    bound: Option<i64>,
}

struct ControlFlow<'a> {
    successors: HashMap<usize, Vec<usize>>,
    predecessors: HashMap<usize, Vec<usize>>,
    terminators: HashMap<usize, MirTerminator>,
    defs: HashMap<usize, MirInst>,
    blocks: Vec<&'a MirBlock>,
}

impl<'a> ControlFlow<'a> {
    fn new(func: &'a MirFunction) -> Self {
        let mut successors = HashMap::new();
        let mut predecessors: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut terminators = HashMap::new();
        let mut defs = HashMap::new();
        let mut blocks = Vec::new();
        for block in &func.blocks {
            let succ = match &block.terminator {
                MirTerminator::Br(target) => vec![*target],
                MirTerminator::BrCond(_, t, f) => vec![*t, *f],
                _ => Vec::new(),
            };
            for target in &succ {
                predecessors.entry(*target).or_default().push(block.id);
            }
            successors.insert(block.id, succ);
            terminators.insert(block.id, block.terminator.clone());
            for inst in &block.insts {
                if let Some(result) = inst.result {
                    defs.insert(result, inst.clone());
                }
            }
            blocks.push(block);
        }
        Self {
            successors,
            predecessors,
            terminators,
            defs,
            blocks,
        }
    }

    /// Back edges found by a depth-first search; `(tail, header)`.
    fn back_edges(&self) -> Vec<(usize, usize)> {
        let mut state: HashMap<usize, u8> = HashMap::new();
        let mut edges = Vec::new();
        let mut roots: Vec<usize> = self.successors.keys().copied().collect();
        roots.sort_unstable();
        for root in roots {
            if state.get(&root).copied().unwrap_or(0) == 0 {
                self.dfs(root, &mut state, &mut edges);
            }
        }
        edges
    }

    fn dfs(&self, node: usize, state: &mut HashMap<usize, u8>, edges: &mut Vec<(usize, usize)>) {
        state.insert(node, 1);
        let mut succ = self.successors.get(&node).cloned().unwrap_or_default();
        succ.sort_unstable();
        for target in succ {
            match state.get(&target).copied().unwrap_or(0) {
                0 => self.dfs(target, state, edges),
                1 => edges.push((node, target)),
                _ => {}
            }
        }
        state.insert(node, 2);
    }

    fn natural_loops(&self) -> Vec<LoopInfo> {
        let mut loops: HashMap<usize, HashSet<usize>> = HashMap::new();
        for (tail, header) in self.back_edges() {
            let mut body = HashSet::from([header]);
            let mut stack = vec![tail];
            while let Some(node) = stack.pop() {
                if !body.insert(node) {
                    continue;
                }
                if let Some(preds) = self.predecessors.get(&node) {
                    for pred in preds {
                        if *pred != header {
                            stack.push(*pred);
                        }
                    }
                }
            }
            loops.entry(header).or_default().extend(body);
        }

        let mut out: Vec<LoopInfo> = loops
            .into_iter()
            .map(|(header, blocks)| {
                let bound = self.loop_bound(header, &blocks);
                LoopInfo {
                    header,
                    blocks,
                    bound,
                }
            })
            .collect();
        out.sort_unstable_by_key(|lp| lp.header);
        out
    }

    /// Recovers `while <induction> <op> <constant>` trip counts. Only the
    /// straight-line two-block loop the MIR lowering emits is recognized; any
    /// other shape reports no bound and the caller keeps the checked push.
    fn loop_bound(&self, header: usize, blocks: &HashSet<usize>) -> Option<i64> {
        let terminator = self.terminators.get(&header)?;
        let (condition, t, f) = match terminator {
            MirTerminator::BrCond(condition, t, f) => (condition, *t, *f),
            _ => return None,
        };
        let MirValue::Temp(condition_temp) = condition else {
            return None;
        };
        let compare = self.defs.get(condition_temp)?;
        let MirOp::ICmp(cmp, left, right) = &compare.op else {
            return None;
        };
        let (value, constant) = match (left, right) {
            (MirValue::Temp(value), MirValue::Const(MirConst::Int(constant))) => {
                (*value, *constant)
            }
            (MirValue::Const(MirConst::Int(constant)), MirValue::Temp(value)) => {
                (*value, *constant)
            }
            _ => return None,
        };
        // Only `<` and `<=` with a positive step are recovered.
        let span = match cmp {
            MirCmp::Lt => constant,
            MirCmp::Le => constant + 1,
            _ => return None,
        };

        let load = self.defs.get(&value)?;
        let MirOp::Load(MirValue::Temp(induction), _) = &load.op else {
            return None;
        };
        let induction = *induction;

        // Exactly one initialisation before the loop and one increment inside,
        // both on the same alloca.
        let mut initial = None;
        let mut step = None;
        let mut updates = 0;
        for block in &self.blocks {
            for inst in &block.insts {
                let MirOp::Store(MirValue::Temp(stored), stored_value) = &inst.op else {
                    continue;
                };
                if *stored != induction {
                    continue;
                }
                if blocks.contains(&block.id) {
                    let MirValue::Temp(source) = stored_value else {
                        return None;
                    };
                    let def = self.defs.get(source)?;
                    let MirOp::Add(a, b) = &def.op else {
                        return None;
                    };
                    let (step_value, delta) = match (a, b) {
                        (MirValue::Temp(v), MirValue::Const(MirConst::Int(d))) => (*v, *d),
                        (MirValue::Const(MirConst::Int(d)), MirValue::Temp(v)) => (*v, *d),
                        _ => return None,
                    };
                    let load = self.defs.get(&step_value)?;
                    let MirOp::Load(MirValue::Temp(loaded), _) = &load.op else {
                        return None;
                    };
                    if *loaded != induction || delta <= 0 {
                        return None;
                    }
                    step = Some(delta);
                    updates += 1;
                } else {
                    let MirValue::Const(MirConst::Int(start)) = stored_value else {
                        return None;
                    };
                    if initial.is_some() {
                        return None;
                    }
                    initial = Some(*start);
                }
            }
        }
        if updates != 1 {
            return None;
        }

        let start = initial?;
        let step = step?;
        let iterations = if span <= start {
            0
        } else {
            (span - start + step - 1) / step
        };

        // The bound only holds when the loop body is a single block that runs
        // on every iteration. The header could otherwise skip the increment
        // and the loop would run longer than the arithmetic suggests.
        let body: Vec<usize> = blocks.iter().copied().filter(|b| *b != header).collect();
        if body.len() != 1 {
            return None;
        }
        let body_block = body[0];
        let successor_in_loop = |target: usize| blocks.contains(&target) && target != header;
        if !(successor_in_loop(t) || successor_in_loop(f)) {
            return None;
        }
        if !matches!(self.terminators.get(&body_block), Some(MirTerminator::Br(target)) if *target == header)
        {
            return None;
        }
        Some(iterations)
    }

    /// Dominator sets for every block, computed by the usual iterative
    /// intersection over predecessors. The entry block is the lowest-numbered
    /// block with no predecessors.
    fn dominators(&self) -> HashMap<usize, HashSet<usize>> {
        let all: HashSet<usize> = self.successors.keys().copied().collect();
        let entry = self
            .successors
            .keys()
            .copied()
            .filter(|b| {
                self.predecessors
                    .get(b)
                    .map(|p| p.is_empty())
                    .unwrap_or(true)
            })
            .min()
            .or_else(|| self.successors.keys().copied().min());
        let Some(entry) = entry else {
            return HashMap::new();
        };
        let mut dom: HashMap<usize, HashSet<usize>> = all
            .iter()
            .map(|b| {
                if *b == entry {
                    (*b, HashSet::from([entry]))
                } else {
                    (*b, all.clone())
                }
            })
            .collect();
        loop {
            let mut changed = false;
            for block in all.iter().copied() {
                if block == entry {
                    continue;
                }
                let preds = self.predecessors.get(&block).cloned().unwrap_or_default();
                let mut next = if preds.is_empty() {
                    HashSet::from([block])
                } else {
                    let mut iter = preds.iter().filter_map(|p| dom.get(p));
                    let first = iter.next().cloned().unwrap_or_else(|| all.clone());
                    iter.fold(first, |acc, other| {
                        acc.intersection(other).copied().collect()
                    })
                };
                next.insert(block);
                if dom.get(&block) != Some(&next) {
                    dom.insert(block, next);
                    changed = true;
                }
            }
            if !changed {
                return dom;
            }
        }
    }

    /// True when `block` is the successor of the loop header that lies inside
    /// the loop, i.e. the first block executed on every iteration.
    fn is_body_entry(&self, lp: &LoopInfo, block: usize) -> bool {
        let Some(terminator) = self.terminators.get(&lp.header) else {
            return false;
        };
        match terminator {
            MirTerminator::Br(target) => *target == block,
            MirTerminator::BrCond(_, t, f) => {
                let inside = |target: usize| lp.blocks.contains(&target) && target != lp.header;
                (inside(*t) && *t == block) || (inside(*f) && *f == block)
            }
            _ => false,
        }
    }

    /// True if `start` can reach `target` without passing through `blocked`.
    /// This distinguishes a vector read after an outer-loop iteration from a
    /// read that occurs between allocation and the push loop for the same
    /// vector instance.
    fn reaches_without(&self, start: usize, target: usize, blocked: usize) -> bool {
        if start == blocked {
            return false;
        }
        let mut pending = vec![start];
        let mut seen = HashSet::new();
        while let Some(block) = pending.pop() {
            if block == target {
                return true;
            }
            if block == blocked || !seen.insert(block) {
                continue;
            }
            pending.extend(self.successors.get(&block).into_iter().flatten().copied());
        }
        false
    }

    /// Returns the limit for a canonical `i = 0; while i < limit; i += 1`
    /// loop with one body block and no alternate path around the increment.
    fn dynamic_unit_loop_limit(&self, header: usize, blocks: &HashSet<usize>) -> Option<MirValue> {
        let MirTerminator::BrCond(condition, body, exit) = self.terminators.get(&header)? else {
            return None;
        };
        let MirValue::Temp(condition) = condition else {
            return None;
        };
        let MirOp::ICmp(MirCmp::Lt, MirValue::Temp(index), limit) = &self.defs.get(condition)?.op
        else {
            return None;
        };
        if !matches!(limit, MirValue::Temp(_) | MirValue::Const(MirConst::Int(_))) {
            return None;
        }
        if !blocks.contains(body) || blocks.contains(exit) {
            return None;
        }
        let load = self.defs.get(index)?;
        let MirOp::Load(MirValue::Temp(index_slot), _) = load.op else {
            return None;
        };

        // The loop proof depends on the counter changing only through the
        // checked increment below. A pointer escape could mutate the slot
        // without appearing as another Store in MIR.
        for block in &self.blocks {
            if !blocks.contains(&block.id) {
                continue;
            }
            for inst in &block.insts {
                if temps_used(&inst.op).contains(&index_slot)
                    && !matches!(&inst.op,
                        MirOp::Load(MirValue::Temp(slot), _) if *slot == index_slot
                    )
                    && !matches!(&inst.op,
                        MirOp::Store(MirValue::Temp(slot), _) if *slot == index_slot
                    )
                {
                    return None;
                }
            }
        }

        let body_blocks: Vec<_> = blocks
            .iter()
            .copied()
            .filter(|block| *block != header)
            .collect();
        if body_blocks.len() != 1
            || !matches!(self.terminators.get(&body_blocks[0]), Some(MirTerminator::Br(target)) if *target == header)
        {
            return None;
        }

        let mut initial_stores = 0;
        let mut increments = 0;
        for block in &self.blocks {
            for inst in &block.insts {
                let MirOp::Store(MirValue::Temp(slot), value) = &inst.op else {
                    continue;
                };
                if *slot != index_slot {
                    continue;
                }
                if blocks.contains(&block.id) {
                    let MirValue::Temp(next) = value else {
                        return None;
                    };
                    let MirOp::Add(left, right) = &self.defs.get(next)?.op else {
                        return None;
                    };
                    let step = matches!((left, right),
                    (MirValue::Temp(loaded), MirValue::Const(MirConst::Int(1))) if {
                        matches!(self.defs.get(loaded).map(|inst| &inst.op),
                            Some(MirOp::Load(MirValue::Temp(slot), _)) if *slot == index_slot)
                    }) || matches!((left, right),
                    (MirValue::Const(MirConst::Int(1)), MirValue::Temp(loaded)) if {
                        matches!(self.defs.get(loaded).map(|inst| &inst.op),
                            Some(MirOp::Load(MirValue::Temp(slot), _)) if *slot == index_slot)
                    });
                    if !step {
                        return None;
                    }
                    increments += 1;
                } else if matches!(value, MirValue::Const(MirConst::Int(0))) {
                    initial_stores += 1;
                } else {
                    return None;
                }
            }
        }
        (initial_stores == 1 && increments == 1).then(|| limit.clone())
    }

    /// Produces a deliberately small symbolic form for integer expressions
    /// used as allocation capacities and loop limits. A stack load is stable
    /// only when its slot is not written anywhere in the loop body.
    fn symbolic_value(&self, value: &MirValue, loop_blocks: &HashSet<usize>) -> Option<String> {
        fn visit(
            cfg: &ControlFlow<'_>,
            value: &MirValue,
            loop_blocks: &HashSet<usize>,
            seen: &mut HashSet<usize>,
        ) -> Option<String> {
            match value {
                MirValue::Const(MirConst::Int(value)) => Some(format!("i:{value}")),
                MirValue::Temp(temp) => {
                    if !seen.insert(*temp) {
                        return None;
                    }
                    let result = match &cfg.defs.get(temp)?.op {
                        MirOp::Load(MirValue::Temp(slot), _) => {
                            let changed_in_loop = cfg.blocks.iter().any(|block| {
                                loop_blocks.contains(&block.id)
                                    && block.insts.iter().any(|inst| {
                                        temps_used(&inst.op).contains(slot)
                                            && !matches!(&inst.op,
                                                MirOp::Load(MirValue::Temp(dst), _) if dst == slot
                                            )
                                    })
                            });
                            (!changed_in_loop).then(|| format!("load:{slot}"))
                        }
                        MirOp::Add(a, b) => binary(cfg, "add", a, b, loop_blocks, seen),
                        MirOp::Sub(a, b) => binary(cfg, "sub", a, b, loop_blocks, seen),
                        MirOp::Mul(a, b) => binary(cfg, "mul", a, b, loop_blocks, seen),
                        MirOp::SDiv(a, b) => binary(cfg, "sdiv", a, b, loop_blocks, seen),
                        MirOp::SRem(a, b) => binary(cfg, "srem", a, b, loop_blocks, seen),
                        MirOp::Shl(a, b) => binary(cfg, "shl", a, b, loop_blocks, seen),
                        MirOp::Shr(a, b) => binary(cfg, "shr", a, b, loop_blocks, seen),
                        _ => None,
                    };
                    seen.remove(temp);
                    result
                }
                _ => None,
            }
        }

        fn binary(
            cfg: &ControlFlow<'_>,
            op: &str,
            left: &MirValue,
            right: &MirValue,
            loop_blocks: &HashSet<usize>,
            seen: &mut HashSet<usize>,
        ) -> Option<String> {
            Some(format!(
                "{op}({},{})",
                visit(cfg, left, loop_blocks, seen)?,
                visit(cfg, right, loop_blocks, seen)?
            ))
        }

        visit(self, value, loop_blocks, &mut HashSet::new())
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, cached_length_pushes, elided_pushes};
    use crate::compiler::mir::{
        DataType, MirBlock, MirCmp, MirConst, MirFunction, MirInst, MirOp, MirTerminator, MirType,
        MirValue,
    };
    use std::collections::HashSet;

    fn dynamic_capacity_loop(step: i64) -> MirFunction {
        let i64_ty = MirType {
            data_type: DataType::I64,
        };
        let ptr_ty = MirType {
            data_type: DataType::List,
        };
        let c = |value| MirValue::Const(MirConst::Int(value));
        MirFunction {
            name: "main".into(),
            params: Vec::new(),
            ret_type: DataType::None,
            body_hash: 0,
            noinline: false,
            unwind_scopes: Vec::new(),
            blocks: vec![
                MirBlock {
                    id: 0,
                    label: "entry".into(),
                    insts: vec![
                        MirInst {
                            result: Some(0),
                            op: MirOp::Alloca(ptr_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(1),
                            op: MirOp::Alloca(i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(2),
                            op: MirOp::Alloca(i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: None,
                            op: MirOp::Store(MirValue::Temp(2), c(1024)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(3),
                            op: MirOp::Load(MirValue::Temp(2), i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(4),
                            op: MirOp::SDiv(MirValue::Temp(3), c(8)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(5),
                            op: MirOp::Call(
                                MirValue::Global("vec.with.capacity.i64".into()),
                                vec![MirValue::Temp(4)],
                                ptr_ty.clone(),
                            ),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: None,
                            op: MirOp::Store(MirValue::Temp(0), MirValue::Temp(5)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: None,
                            op: MirOp::Store(MirValue::Temp(1), c(0)),
                            loc: (1, 1),
                        },
                    ],
                    terminator: MirTerminator::Br(1),
                },
                MirBlock {
                    id: 1,
                    label: "header".into(),
                    insts: vec![
                        MirInst {
                            result: Some(6),
                            op: MirOp::Load(MirValue::Temp(1), i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(7),
                            op: MirOp::Load(MirValue::Temp(2), i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(8),
                            op: MirOp::SDiv(MirValue::Temp(7), c(8)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(9),
                            op: MirOp::ICmp(MirCmp::Lt, MirValue::Temp(6), MirValue::Temp(8)),
                            loc: (1, 1),
                        },
                    ],
                    terminator: MirTerminator::BrCond(MirValue::Temp(9), 2, 3),
                },
                MirBlock {
                    id: 2,
                    label: "body".into(),
                    insts: vec![
                        MirInst {
                            result: Some(10),
                            op: MirOp::Load(MirValue::Temp(0), ptr_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(11),
                            op: MirOp::Call(
                                MirValue::Global("vec.push.i64".into()),
                                vec![MirValue::Temp(10), c(7)],
                                ptr_ty.clone(),
                            ),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: None,
                            op: MirOp::Store(MirValue::Temp(0), MirValue::Temp(11)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(12),
                            op: MirOp::Load(MirValue::Temp(1), i64_ty.clone()),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: Some(13),
                            op: MirOp::Add(MirValue::Temp(12), c(step)),
                            loc: (1, 1),
                        },
                        MirInst {
                            result: None,
                            op: MirOp::Store(MirValue::Temp(1), MirValue::Temp(13)),
                            loc: (1, 1),
                        },
                    ],
                    terminator: MirTerminator::Br(1),
                },
                MirBlock {
                    id: 3,
                    label: "exit".into(),
                    insts: Vec::new(),
                    terminator: MirTerminator::Ret(None),
                },
            ],
        }
    }

    fn growing_vector_loop(step: i64) -> MirFunction {
        let mut func = dynamic_capacity_loop(step);
        let allocation = func.blocks[0]
            .insts
            .iter_mut()
            .find(|inst| inst.result == Some(5))
            .unwrap();
        allocation.op = MirOp::Call(
            MirValue::Global("rt_list_create".into()),
            vec![
                MirValue::Const(MirConst::Int(4)),
                MirValue::Const(MirConst::Int(8)),
            ],
            MirType {
                data_type: DataType::List,
            },
        );
        func
    }

    #[test]
    fn fresh_vector_push_loop_tracks_its_length_instead_of_loading_the_header() {
        let func = growing_vector_loop(1);
        let cached = cached_length_pushes(&func, &HashSet::from([0, 1, 2]));
        assert_eq!(cached.get(&11), Some(&5));
    }

    #[test]
    fn fresh_vector_push_loop_rejects_non_unit_induction() {
        let func = growing_vector_loop(2);
        assert!(cached_length_pushes(&func, &HashSet::from([0, 1, 2])).is_empty());
    }

    #[test]
    fn fresh_vector_push_loop_rejects_reads_inside_the_loop() {
        let mut func = growing_vector_loop(1);
        func.blocks[2].insts.insert(
            1,
            MirInst {
                result: Some(14),
                op: MirOp::Call(
                    MirValue::Global("vec.len".into()),
                    vec![MirValue::Temp(10)],
                    MirType {
                        data_type: DataType::I64,
                    },
                ),
                loc: (1, 1),
            },
        );
        assert!(cached_length_pushes(&func, &HashSet::from([0, 1, 2])).is_empty());
    }

    #[test]
    fn fresh_vector_push_loop_rejects_unstored_push_results() {
        let mut func = growing_vector_loop(1);
        func.blocks[2].insts.remove(2);
        assert!(cached_length_pushes(&func, &HashSet::from([0, 1, 2])).is_empty());
    }

    #[test]
    fn fresh_vector_push_loop_rejects_a_null_carrier_before_the_loop() {
        let mut func = growing_vector_loop(1);
        let allocation_store = func.blocks[0]
            .insts
            .iter()
            .position(|inst| {
                matches!(
                    &inst.op,
                    MirOp::Store(MirValue::Temp(0), MirValue::Temp(5))
                )
            })
            .unwrap();
        func.blocks[0].insts.insert(
            allocation_store + 1,
            MirInst {
                result: None,
                op: MirOp::Store(
                    MirValue::Temp(0),
                    MirValue::Const(MirConst::None),
                ),
                loc: (1, 1),
            },
        );
        assert!(cached_length_pushes(&func, &HashSet::from([0, 1, 2])).is_empty());
    }

    #[test]
    fn dynamic_capacity_equal_to_unit_loop_bound_elides_push_check() {
        let func = dynamic_capacity_loop(1);
        let cfg = ControlFlow::new(&func);
        let loops = cfg.natural_loops();
        assert_eq!(loops.len(), 1);
        let limit = cfg.dynamic_unit_loop_limit(loops[0].header, &loops[0].blocks);
        assert!(limit.is_some());
        assert_eq!(
            cfg.symbolic_value(&MirValue::Temp(4), &loops[0].blocks),
            cfg.symbolic_value(&limit.unwrap(), &loops[0].blocks)
        );
        let pushes = elided_pushes(&func);
        assert!(pushes.unchecked.contains(&11));
        assert!(pushes.null_checked.contains(&11));
    }

    #[test]
    fn dynamic_capacity_does_not_elide_a_non_unit_loop() {
        assert!(
            !elided_pushes(&dynamic_capacity_loop(2))
                .unchecked
                .contains(&11)
        );
    }

    #[test]
    fn dynamic_capacity_rejects_escaped_loop_state() {
        let mut func = dynamic_capacity_loop(1);
        func.blocks[2].insts.insert(
            0,
            MirInst {
                result: Some(14),
                op: MirOp::Call(
                    MirValue::Global("mutate".into()),
                    vec![MirValue::Temp(1), MirValue::Temp(2)],
                    MirType {
                        data_type: DataType::None,
                    },
                ),
                loc: (1, 1),
            },
        );
        assert!(!elided_pushes(&func).unchecked.contains(&11));
    }
}
