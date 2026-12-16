// Scope-exit release of owned locals.
//
// The compiler releases an owned pointer in exactly one place that used to
// exist: the rebind in `set x = ...`. A value that was never rebound was never
// released at all, so:
//
//     fn f: () :i64 {
//         set v = [] :vec[i64] mut     // allocated
//         return 1                     // v is still live here
//     }
//
// leaked the vector on every call, and a loop body that built a value per
// iteration leaked once per iteration. That is the mechanism behind the C2
// allocation kernel's growth, and it is a correctness problem before it is a
// performance one.
//
// Releasing at scope exit has one dangerous failure mode: freeing a value the
// caller now owns. Three things prevent that here:
//
//   1. A local that escapes — returned, or stored into a struct, global, or
//      collection — is recorded and skipped.
//   2. Only locals whose type is an owned pointer are released. Scalars, and
//      borrows of someone else's storage, are left alone.
//   3. The walk stops at the first `break`, `continue`, or `return` in the
//      body. After such a statement the remaining statements are not reachable
//      on that path, so releasing what follows would release values that were
//      never bound on that path.
//
// This is deliberately conservative. A missed release is a leak, which is what
// we had before; a wrong release is a use-after-free, which is worse.

use super::MirLower;
use crate::compiler::mir::{MirConst, MirInst, MirOp, MirType, MirUnwindScope, MirValue};
use crate::parser::ast::DataType;

/// True when a local of this type owns the pointer it holds and must therefore
/// be released when it goes out of scope.
///
/// Mirrors `ownership_of` in `stmt.rs`: the destructor decision is made from
/// the semantic type, never from LLVM's `ptr`. `Borrowed` is the important
/// exclusion — a `&vec` points at storage someone else owns, so releasing it
/// here would free the owner's vector.
fn owns_pointer_on_scope_exit(ty: &DataType) -> bool {
    matches!(
        ty,
        DataType::Str
            | DataType::Vector { .. }
            | DataType::Map { .. }
            | DataType::Dict
            | DataType::List
            | DataType::Box { .. }
            | DataType::Atomic { .. }
    )
}

impl MirLower {
    /// Enter a new lexical scope.
    pub(crate) fn begin_scope(&mut self) {
        let id = self.next_unwind_scope;
        self.next_unwind_scope += 1;
        // Where the scope opens. The registration of the scope goes here,
        // ahead of everything the scope does, so a panic in the first
        // statement of the scope still finds the frame open.
        let entry_block = self.current_block;
        let entry_index = self
            .func
            .blocks
            .get(entry_block)
            .map(|block| block.insts.len())
            .unwrap_or(0);
        // Every scope registers itself, even one that owns nothing: the
        // registration names the release of the scope, and the release has to
        // exist for the name to point at.
        if self.panic_strategy.needs_drop_glue() {
            while self.unwind_scopes.len() <= id {
                let next = self.unwind_scopes.len();
                self.unwind_scopes.push(MirUnwindScope {
                    id: next,
                    locals: Vec::new(),
                });
            }
        }
        self.scope_stack.push(crate::compiler::mir::lower::ScopeFrame {
            unwind_id: id,
            entry_block,
            entry_index,
            ..crate::compiler::mir::lower::ScopeFrame::default()
        });
    }

    /// Leave the innermost scope, releasing what it owned.
    pub(crate) fn end_scope_and_release(&mut self) {
        self.release_scope_locals();
        self.close_unwind_scope();
        self.scope_stack.pop();
    }

    /// Register the scope with the runtime, and give it back when it closes.
    ///
    /// The registration is what an unwinding panic releases: the scope says
    /// what it owns when it opens, and the runtime calls the release of the
    /// scope if a panic travels through it.
    ///
    /// The registration goes at the head of the scope and the release of the
    /// registration at its tail, so the frame is open for the whole of the
    /// scope and closed once it ends.
    fn close_unwind_scope(&mut self) {
        if !self.panic_strategy.needs_drop_glue() {
            return;
        }
        let Some(frame) = self.scope_stack.last() else {
            return;
        };
        let id = frame.unwind_id;
        let entry_block = frame.entry_block;
        let entry_index = frame.entry_index;

        if let Some(block) = self.func.blocks.get_mut(entry_block) {
            let index = entry_index.min(block.insts.len());
            block.insts.insert(
                index,
                MirInst {
                    result: None,
                    op: MirOp::UnwindPush { scope: id },
                    loc: (0, 0),
                },
            );
        }

        let block = self.current_block;
        self.func.blocks[block].push(None, MirOp::UnwindPop, (0, 0));
    }

    /// Record that a scope owns a local, for the drop glue of a panic.
    ///
    /// The record is made when the local is declared and not when the scope
    /// ends: a scope that a `return` leaves open never ends, and the values
    /// it holds still have to be released if a panic travels through it.
    fn record_unwind_local(&mut self, scope_index: usize, slot: usize, ty: DataType) {
        if !self.panic_strategy.needs_drop_glue() {
            return;
        }
        let id = self.scope_stack[scope_index].unwind_id;
        while self.unwind_scopes.len() <= id {
            let next = self.unwind_scopes.len();
            self.unwind_scopes.push(MirUnwindScope {
                id: next,
                locals: Vec::new(),
            });
        }
        let scope = &mut self.unwind_scopes[id];
        // The same slot twice means the local was rebound: the slot holds one
        // value, and the release reads the slot.
        scope.locals.retain(|(existing, _)| *existing != slot);
        scope.locals.push((slot, ty));
    }

    /// Give the frames of the scopes that are still open back to the runtime.
    ///
    /// A `return` leaves every open scope at once, so it hands back all of
    /// them in one go. The number is the number of scopes that were entered:
    /// every scope registers itself when it opens.
    pub(crate) fn release_unwind_frames(&mut self) {
        if !self.panic_strategy.needs_drop_glue() {
            return;
        }
        let count = self.scope_stack.len();
        if count == 0 {
            return;
        }
        let block = self.current_block;
        self.func.blocks[block].push(
            None,
            MirOp::UnwindPopAll { count: count as usize },
            (0, 0),
        );
    }

    /// Give back the frames of the scopes above `depth`.
    ///
    /// A `break` or a `continue` leaves the scopes the loop opened behind, and
    /// the frames they registered with the runtime have to be given back
    /// before the jump.
    pub(crate) fn release_unwind_frames_to(&mut self, depth: usize) {
        if !self.panic_strategy.needs_drop_glue() {
            return;
        }
        let count = self.scope_stack.len().saturating_sub(depth);
        if count == 0 {
            return;
        }
        let block = self.current_block;
        self.func.blocks[block].push(
            None,
            MirOp::UnwindPopAll { count: count as usize },
            (0, 0),
        );
    }

    fn frame_mut(&mut self) -> &mut crate::compiler::mir::lower::ScopeFrame {
        // A `lower_statement` always runs inside at least the function scope,
        // but codegen entry points can reach lowering without it; keep a frame
        // alive rather than panicking on an empty stack.
        if self.scope_stack.is_empty() {
            self.scope_stack
                .push(crate::compiler::mir::lower::ScopeFrame::default());
        }
        self.scope_stack.last_mut().expect("frame just ensured")
    }

    /// Record a local that owns its pointer, so scope exit can release it.
    ///
    /// Re-binding an existing name replaces the previous entry: the old value
    /// is released by the rebind itself, and the new one is what scope exit owns.
    pub(crate) fn track_owned_local(&mut self, name: &str, slot: usize, ty: DataType) {
        if !owns_pointer_on_scope_exit(&ty) {
            return;
        }
        // A name may be declared in an enclosing scope and rebound in a nested
        // one — `set v = []` in a loop body followed by `set v = push(v, x)` in
        // a loop inside it. Both are the same slot, so ownership belongs to the
        // DECLARING scope. Recording it in both frames would release it twice:
        // once when the inner scope ended and once when the outer did, and the
        // second release is a double free.
        //
        // So the search runs from innermost outward, an existing entry is
        // updated in place, and any same-named entries in scopes nested deeper
        // than the declaring one are dropped as shadowing duplicates.
        let mut found: Option<usize> = None;
        for (index, frame) in self.scope_stack.iter().enumerate() {
            if frame.owned_locals.iter().any(|(n, _, _)| n == name) {
                found = Some(index);
                break;
            }
        }
        match found {
            Some(index) => {
                self.scope_stack[index]
                    .owned_locals
                    .retain(|(n, _, _)| n != name);
                self.scope_stack[index]
                    .owned_locals
                    .push((name.to_string(), slot, ty.clone()));
                self.record_unwind_local(index, slot, ty);
            }
            None => {
                let index = self.scope_stack.len().saturating_sub(1);
                self.scope_stack[index]
                    .owned_locals
                    .push((name.to_string(), slot, ty.clone()));
                self.record_unwind_local(index, slot, ty);
            }
        }
    }

    /// Record that the slot of a parameter owns the value it holds now.
    ///
    /// A parameter of a type that counts its holders -- a string, an atomic
    /// cell -- holds the value of the caller: the callee borrows it, and the
    /// caller is still reading it. A rebind gives the slot a value of its
    /// own, and that value is released when the call ends.
    ///
    /// The record goes to the frame of the function. The slot of a parameter
    /// is alive for the whole call, and the value it holds must not be
    /// released when the block around the rebind ends.
    pub(crate) fn track_param_slot_owned(&mut self, name: &str, slot: usize, ty: DataType) {
        if !owns_pointer_on_scope_exit(&ty) {
            return;
        }
        // The frame of the function is the first one: it is opened when the
        // body is lowered, and every scope the body opens comes after it.
        let index = 0;
        let Some(frame) = self.scope_stack.get_mut(index) else {
            return;
        };
        // The same slot twice means the parameter was rebound again: the slot
        // holds one value, and the release reads the slot.
        frame.owned_locals.retain(|(_, existing, _)| *existing != slot);
        frame
            .owned_locals
            .push((name.to_string(), slot, ty.clone()));
        self.record_unwind_local(index, slot, ty);
    }

    /// Record that a local's value was moved to somebody else.
    ///
    /// The value is not released here any more: the new owner releases it.
    /// The slot is cleared as well, so that a release of the slot -- at the
    /// end of the scope, or when the binding is rebound -- finds nothing to
    /// free. The slot keeps the pointer otherwise, and the pointer is the
    /// value the new owner released by mistake.
    ///
    /// The move is what a call by value does with a value of a type with a
    /// single owner, and what `move::` does with any value. Before this, the
    /// caller released the value it had just handed over and the callee
    /// released it as well: the same allocation was freed twice, and the
    /// runtime said so with `double free detected in tcache 2`.
    pub(crate) fn mark_local_moved(&mut self, name: &str) {
        if let Some(&slot) = self.vars.get(name) {
            let ty = self
                .var_types
                .get(name)
                .cloned()
                .unwrap_or(DataType::Unknown);
            if super::stmt::is_owned_ptr_type(&ty) {
                let last = self.current_block;
                self.func.blocks[last].push(
                    None,
                    MirOp::Store(MirValue::temp(slot), MirValue::Const(MirConst::None)),
                    (0, 0),
                );
            }
            // The value belongs to the callee now. The call that took it over
            // may hand the same storage back -- the collection mutators do
            // exactly that -- and then the binding owns it again.
            self.moved_slots.insert(slot);
            self.forget_escaped_slot(slot);
        }
    }

    /// Record that a local's value escaped and must not be released here.
    ///
    /// The record is the *slot* of the local and not its name: the slot is
    /// the storage that holds the value, and the name says nothing about
    /// which value it holds.
    ///
    /// The value that escaped belongs to whoever holds it now: a caller that
    /// received it back, a global that stores it, or a struct that keeps it
    /// in one of its fields. The holder of it is reading it, and the scope
    /// that owns the slot must not release it.
    pub(crate) fn mark_local_escaped(&mut self, name: &str) {
        let Some(&slot) = self.vars.get(name) else {
            // A global is not released at the end of a scope, so there is
            // nothing to escape.
            return;
        };
        self.kept_slots.insert(slot);
        self.forget_escaped_slot(slot);
    }

    /// Take a slot out of the drop glue of the scopes.
    ///
    /// The glue releases what a scope owns when a panic travels through it.
    /// A value that escaped is not ours any more, and the glue must not
    /// release it.
    fn forget_escaped_slot(&mut self, slot: usize) {
        if self.panic_strategy.needs_drop_glue() {
            for scope in self.unwind_scopes.iter_mut() {
                scope.locals.retain(|(existing, _)| *existing != slot);
            }
        }
    }

    /// Record that a value that a callee took over came back.
    ///
    /// The collection mutators are the case: `vec::push(v, x)` takes the
    /// vector over and hands the same storage back, and the binding owns it
    /// again.
    pub(crate) fn clear_moved_escape(&mut self, slot: usize) {
        self.moved_slots.remove(&slot);
    }

    /// Record that a value somebody else keeps is not ours any more.
    ///
    /// The value in the slot was replaced by another one: the holder of the
    /// old value keeps it, and the new value belongs to the slot.
    pub(crate) fn clear_kept_escape(&mut self, slot: usize) {
        self.kept_slots.remove(&slot);
    }

    /// Stop the innermost scope's exit walk: the rest of the body is not on
    /// this path.
    pub(crate) fn block_scope_exit(&mut self) {
        self.frame_mut().blocked = true;
    }

    /// Release what a slot owns, and empty the slot afterwards.
    ///
    /// The slot is emptied so that a second release of the same slot finds
    /// nothing to free. Every alloca is hoisted to the entry block of the
    /// function, so the slot of a local is a single stack slot for the whole
    /// function — a local that is declared inside a conditional block keeps
    /// its slot across the iterations of the loop around it. The release at
    /// the end of the scope ran on every iteration, and the second one freed
    /// a value that was already freed. The runtime said so with `double free
    /// detected in tcache 2`.
    ///
    /// Emptying the slot is what a move does as well — see
    /// `mark_local_moved`: the value belongs to somebody else now, and the
    /// slot must not hand it out a second time.
    fn release_owned_slot(&mut self, slot: usize, ty: &DataType) {
        let ownership = super::stmt::ownership_of(ty);
        if matches!(
            ownership,
            crate::compiler::mir::Ownership::Borrowed | crate::compiler::mir::Ownership::None
        ) {
            return;
        }
        let temp = self.new_temp();
        let block = self.current_block;
        self.func.blocks[block].push(
            Some(temp),
            MirOp::Load(
                MirValue::temp(slot),
                MirType {
                    data_type: ty.clone(),
                },
            ),
            (0, 0),
        );
        if let DataType::Box { inner } = ty {
            // A box owns its payload, so the release walks the chain.
            self.emit_box_drop(MirValue::temp(temp), inner, (0, 0));
        } else {
            self.func.blocks[block].push(
                None,
                MirOp::Drop(MirValue::temp(temp), ownership),
                (0, 0),
            );
        }
        // The slot is empty now. A release that runs again — on the next
        // iteration of the loop the local was declared in, or on the path
        // that leaves the scope a different way — finds nothing to free.
        self.func.blocks[block].push(
            None,
            MirOp::Store(MirValue::temp(slot), MirValue::Const(MirConst::None)),
            (0, 0),
        );
    }

    /// True when the value in a slot belongs to somebody else.
    ///
    /// A local that a constructor stores, or that a return hands back, or
    /// that was moved into a call, belongs to somebody else now. A rebind
    /// of that local must not release the old value: the holder of it is
    /// reading it.
    pub(crate) fn local_is_escaped(&self, slot: usize) -> bool {
        self.moved_slots.contains(&slot) || self.kept_slots.contains(&slot)
    }

    /// True when the slot still belongs to the binding it was recorded for.
    ///
    /// A local whose slot was reused by another name is not ours any more.
    /// The slot of a parameter is the one the parameter was given, and it is
    /// released whatever name the binding has now.
    fn slot_still_belongs(&self, name: &str, slot: usize) -> bool {
        if self.borrowed_param_slots.contains(&slot) {
            return true;
        }
        matches!(self.vars.get(name), Some(current) if *current == slot)
    }

    /// Release every tracked local of the innermost scope that is still ours.
    pub(crate) fn release_scope_locals(&mut self) {
        let pending = {
            let Some(frame) = self.scope_stack.last_mut() else {
                return;
            };
            if frame.blocked {
                return;
            }
            std::mem::take(&mut frame.owned_locals)
        };
        if pending.is_empty() {
            return;
        }
        for (name, slot, ty) in pending {
            if self.local_is_escaped(slot) {
                continue;
            }
            // A local whose slot was reused by another name is not ours.
            if !self.slot_still_belongs(&name, slot) {
                continue;
            }
            let ownership = super::stmt::ownership_of(&ty);
            if matches!(
                ownership,
                crate::compiler::mir::Ownership::Borrowed | crate::compiler::mir::Ownership::None
            ) {
                continue;
            }
            self.release_owned_slot(slot, &ty);
        }
    }

    /// Emit releases for the values owned on this return path without removing
    /// their ownership records from the lowering state. This is what a `return`
    /// needs while lowering a control-flow branch.
    ///
    /// `return` used to call `end_scope_and_release`, which releases one frame
    /// and pops it. At the top level of a function body that frame IS the
    /// function's own frame, so every top-level `return` tore the function
    /// scope down. Statements after it then ran against a stack that
    /// `frame_mut` silently refilled, and a local declared before the first
    /// `return` and rebound after it — `set out = []` followed by
    /// `set out = vec::push::str(out, x)` — was tracked in a second frame and
    /// released a second time. That is a double free, and it is why
    /// `owl info --json` aborted with one.
    ///
    /// Removing records here made an early return in one branch erase ownership
    /// from the sibling/fallthrough path. A later rebind then registered that
    /// outer local in an inner loop scope and freed it on every iteration. Keep
    /// the records for that fallthrough path; the drops remain in this return
    /// block, so the returning path still releases each owned local once.
    pub(crate) fn release_all_frames(&mut self) {
        let mut pending: Vec<(String, usize, DataType)> = Vec::new();
        for frame in self.scope_stack.iter_mut() {
            if frame.blocked {
                continue;
            }
            pending.extend(frame.owned_locals.iter().cloned());
            // The escape marks are read, not taken. A function with two
            // returns releases the same locals on both paths, and the first
            // release used to consume the marks — so the second path released
            // the local that the first one had skipped. The local that a
            // return hands back, and the local that was moved into a global,
            // have to stay unreleased on every path.
        }
        if pending.is_empty() {
            return;
        }
        for (name, slot, ty) in pending {
            if self.local_is_escaped(slot) {
                continue;
            }
            // A local whose slot was reused by another name is not ours.
            if !self.slot_still_belongs(&name, slot) {
                continue;
            }
            let ownership = super::stmt::ownership_of(&ty);
            if matches!(
                ownership,
                crate::compiler::mir::Ownership::Borrowed | crate::compiler::mir::Ownership::None
            ) {
                continue;
            }
            self.release_owned_slot(slot, &ty);
        }
    }
}

impl MirLower {
    /// Mark every local referenced by `expr` as having escaped.
    ///
    /// Used for a return expression: if the returned value reads a local, that
    /// local's storage (or a reference into it) is now reachable by the caller,
    /// so releasing it at scope exit would be a use-after-free.
    ///
    /// This walks only the expression forms that can name a local. A call whose
    /// result aliases a captured local is conservatively treated as escaping
    /// that local: over-marking costs a leak, while under-marking costs a
    /// use-after-free.
    pub(crate) fn mark_escaped_in_expression(&mut self, expr: &crate::parser::ast::Expression) {
        use crate::parser::ast::Expression as E;

        match expr {
            E::Identifier(id) => {
                // Every open frame is searched: the local a return hands back
                // is usually declared outside the scope the return sits in.
                let tracked = self
                    .scope_stack
                    .iter()
                    .any(|frame| frame.owned_locals.iter().any(|(n, _, _)| *n == id.name));
                if tracked {
                    self.mark_local_escaped(&id.name);
                }
            }
            E::MemberAccess { .. } => {
                // A field read may hand out a pointer into an owned struct.
                // Only tracked locals are marked, so an unrelated field read is
                // unaffected.
                let names: Vec<String> = self
                    .scope_stack
                    .iter()
                    .flat_map(|frame| {
                        frame
                            .owned_locals
                            .iter()
                            .map(|(n, _, _)| n.clone())
                            .collect::<Vec<String>>()
                    })
                    .collect();
                for name in names {
                    self.mark_local_escaped(&name);
                }
            }
            E::Call { args, .. } => {
                for arg in args {
                    self.mark_escaped_in_expression(arg);
                }
            }
            E::Ascription { expr, .. } => self.mark_escaped_in_expression(expr),
            // `use!` and `macro!` wrap the call they apply to. The wrapper
            // does not hide the names the call reads: a call into a module
            // that hands a local back to the caller — `return use!
            // module::make(local)` — frees the local at the end of the scope
            // when the wrapper is not looked into, and the caller is left
            // with a pointer to released storage.
            E::UseMacro { inner } | E::MacroCall { inner } => {
                self.mark_escaped_in_expression(inner)
            }
            E::BinaryOp { left, right, .. } => {
                self.mark_escaped_in_expression(left);
                self.mark_escaped_in_expression(right);
            }
            E::UnaryOp { operand, .. } => self.mark_escaped_in_expression(operand),
            E::Reference { expr, .. } => self.mark_escaped_in_expression(expr),
            E::Dereference { expr, .. } => self.mark_escaped_in_expression(expr),
            E::Index { .. } => {
                // Indexed reads can yield an interior pointer.
                let names: Vec<String> = self
                    .scope_stack
                    .iter()
                    .flat_map(|frame| {
                        frame
                            .owned_locals
                            .iter()
                            .map(|(n, _, _)| n.clone())
                            .collect::<Vec<String>>()
                    })
                    .collect();
                for name in names {
                    self.mark_local_escaped(&name);
                }
            }
            _ => {}
        }
    }
}
