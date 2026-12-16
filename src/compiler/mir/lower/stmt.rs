use super::MirLower;
use super::collections::lower_index_write;
use super::types::{
    extract_data_type, llvm_elem_type_str, llvm_type_byte_size, pointee_referenced_type,
};
use crate::compiler::location::statement_location;
use crate::compiler::mir::*;
use crate::parser::ast::{AssignmentTarget, DataType, Expression, Literal, Statement};
use crate::types::codegen::llvm_type_str;

/// True when `emit_convert` can safely lower a value of `from` into `to`
/// (both are integer/float/char kinds). Avoids the `Sitofp` fallback that
/// would corrupt non-numeric values such as structs or pointers.
pub(crate) fn needs_convert(from: &DataType, to: &DataType) -> bool {
    use DataType::*;
    let numeric = |t: &DataType| {
        matches!(
            t,
            I8 | I16 | I32 | I64 | I128 | U8 | U16 | U32 | U64 | U128 | Char | F32 | F64
        )
    };
    from != to && *to != DataType::Unknown && numeric(from) && numeric(to)
}

/// Heap-owned pointer types whose slot assignment transfers ownership of the
/// pointer (the slot is responsible for releasing the old value). Arrays are
/// inline value types and references are borrowed, so neither is included.
pub(crate) fn is_owned_ptr_type(ty: &DataType) -> bool {
    matches!(
        ty,
        DataType::Str
            | DataType::Vector { .. }
            | DataType::Map { .. }
            | DataType::Dict
            | DataType::List
            | DataType::Slice { .. }
            | DataType::Set
            | DataType::Box { .. }
            | DataType::Result { .. }
            | DataType::Atomic { .. }
    )
}

/// True for a value that has exactly one owner.
///
/// A string and an atomic cell count their holders, so two bindings may hold
/// the same one and the last holder to let go is the one that frees it. A
/// vector, a map and a box do not: the storage belongs to whoever holds the
/// pointer, and handing it over is a move. The borrow checker already treats
/// these types as moved when they are passed by value, and the lowering has to
/// agree with it -- a value that both the caller and the callee release is
/// freed twice.
pub(crate) fn is_unique_owner_type(ty: &DataType) -> bool {
    crate::compiler::mir::has_single_owner(ty)
}

/// True for a value that counts its holders.
///
/// A string and an atomic cell count them: two bindings may hold the same
/// one, and the last holder to let go is the one that frees it. A holder
/// that takes a value of such a type from somebody else takes a reference
/// of its own, because the holder it took it from keeps its own.
pub(crate) fn is_shared_owner_type(ty: &DataType) -> bool {
    is_owned_ptr_type(ty) && !is_unique_owner_type(ty)
}

/// Classify ownership while the lowering phase still has the semantic type.
/// Codegen must not infer ownership from LLVM's undifferentiated `ptr` type.
///
/// The rule itself lives in `mir::ownership_of`, where the backend can reach
/// it too: the drop glue of an unwinding panic releases the values of a scope
/// and has to know what each one is.
pub(crate) fn ownership_of(ty: &DataType) -> Ownership {
    crate::compiler::mir::ownership_of(ty)
}

/// True when evaluating `expr` yields a pointer *owned by something else* (a
/// variable or a struct field). Assigning a borrow into a slot must retain it,
/// otherwise releasing the source would leave the destination dangling.
fn is_borrow_expression(expr: &Expression) -> bool {
    match expr {
        Expression::Identifier(_) | Expression::MemberAccess { .. } => true,
        Expression::Ascription { expr, .. } => is_borrow_expression(expr),
        _ => false,
    }
}

/// Collection mutators return the same owned collection they update. In
/// `set values = collection::set(values, key, item)`, the assignment must
/// transfer that storage into the same slot without dropping the old pointer
/// first. Otherwise the returned pointer may already have been freed.
fn collection_call_reuses_assignment_target(expr: &Expression, target: &str) -> bool {
    let Expression::Call { name, args, .. } = expr else {
        return false;
    };
    if !collection_mutator_returns_same_storage(name) {
        return false;
    }
    matches!(args.first(), Some(Expression::Identifier(identifier)) if identifier.name == target)
}

/// True when the value stored into a global is the global's own value.
///
/// `set g = g` stores the same pointer, and `set g = vec::push(g, x)`
/// returns the same storage: releasing the old value in either case would
/// free the value that is about to be stored.
///
/// The same holds for a function of C that takes the value by value
/// (`rt_vecs_push_ptr`): the callee owns the value now, and the storage may
/// come back in the result.
fn global_store_reuses_its_own_value(
    lowerer: &MirLower,
    expr: &Expression,
    target: &str,
) -> bool {
    if collection_call_reuses_assignment_target(expr, target) {
        return true;
    }
    if lowerer.call_takes_the_binding_by_value(expr, target) {
        return true;
    }
    matches!(expr, Expression::Identifier(identifier) if identifier.name == target)
}

fn collection_mutator_returns_same_storage(name: &str) -> bool {
    // Source calls use `::`, while resolved compiler names may use `.`. Treat
    // both spellings identically so assignment lowering does not free the
    // collection before storing the pointer returned by its in-place mutator.
    let name = name.replace("::", ".");
    name == "lists.push"
        || name == "vec.push"
        || name.starts_with("vec.push.")
        || name == "map.set"
        || name.starts_with("map.set.")
        || name == "maps.set"
        || name.starts_with("maps.set.")
        || name == "dicts.set"
        || name.starts_with("dicts.set.")
}

#[cfg(test)]
mod collection_mutator_tests {
    use super::{
        collection_mutator_returns_same_storage, is_unique_owner_type, plain_binding_name,
    };
    use crate::parser::ast::{DataType, Expression};

    #[test]
    fn recognizes_source_and_resolved_mutator_names() {
        for name in [
            "vec::push::str",
            "vec.push.str",
            "lists::push",
            "map::set::i64",
            "maps.set",
            "dicts::set::str",
        ] {
            assert!(collection_mutator_returns_same_storage(name), "{name}");
        }

        for name in ["vec::get::str", "strings::concat", "map::get::i64"] {
            assert!(!collection_mutator_returns_same_storage(name), "{name}");
        }
    }

    #[test]
    fn only_values_with_one_owner_are_moved() {
        // A vector, a map and a box own their storage outright: handing one
        // over is a move, and the owner that lets go of it must not release
        // it as well.
        assert!(is_unique_owner_type(&DataType::Vector {
            element_type: Box::new(DataType::I64),
            dynamic: true,
        }));
        assert!(is_unique_owner_type(&DataType::Map {
            key_type: Box::new(DataType::Str),
            value_type: Box::new(DataType::I64),
        }));
        assert!(is_unique_owner_type(&DataType::Box {
            inner: Box::new(DataType::I64),
        }));

        // A raw pointer does not take the ownership over. The callee reads
        // the storage through it, and the program keeps the ownership: this
        // is what `map::keys` and `map::values` take, and emptying the slot
        // of the map made the map come back empty.
        assert!(!is_unique_owner_type(&DataType::Pointer(Box::new(
            DataType::Unknown
        ))));

        // A string and an atomic cell count their holders, so two bindings
        // may hold the same one and neither of them moves.
        assert!(!is_unique_owner_type(&DataType::Str));
        assert!(!is_unique_owner_type(&DataType::Atomic {
            inner: Box::new(DataType::I64),
        }));

        // A borrow is not an owner at all.
        assert!(!is_unique_owner_type(&DataType::Ref {
            inner: Box::new(DataType::Vector {
                element_type: Box::new(DataType::I64),
                dynamic: true,
            }),
        }));
        assert!(!is_unique_owner_type(&DataType::I64));
    }

    #[test]
    fn reads_the_binding_a_value_names() {
        let binding = Expression::Identifier(crate::parser::ast::Identifier {
            name: "values".to_string(),
            data_type: DataType::Vector {
                element_type: Box::new(DataType::I64),
                dynamic: true,
            },
            line: 1,
            column: 1,
        });
        assert_eq!(plain_binding_name(&binding), Some("values"));

        // An ascription reads the binding it wraps.
        let ascribed = Expression::Ascription {
            expr: Box::new(binding),
            target: DataType::Vector {
                element_type: Box::new(DataType::I64),
                dynamic: true,
            },
            data_type: DataType::Vector {
                element_type: Box::new(DataType::I64),
                dynamic: true,
            },
            explicit: true,
        };
        assert_eq!(plain_binding_name(&ascribed), Some("values"));

        // A computed value names no binding.
        let computed = Expression::Literal {
            lit: crate::parser::ast::Literal::Int(1),
            line: 1,
            column: 1,
        };
        assert_eq!(plain_binding_name(&computed), None);
    }
}

impl MirLower {
    /// Keep one more holder of the value.
    ///
    /// The value is copied into a slot that owns it, so the slot has to hold
    /// a holder of its own. A managed string counts its holders in the
    /// runtime, and an atomic cell counts them in the cell itself: the cell
    /// is shared, so the program may hold it in more than one place, and the
    /// last holder to let go is the one that frees it.
    pub(crate) fn emit_retain_of(&mut self, ty: &DataType, value: MirValue, loc: (usize, usize)) {
        let symbol = if matches!(ty, DataType::Atomic { .. }) {
            "rt_atomic_retain"
        } else {
            "rt_managed_retain"
        };
        let last = self.current_block;
        self.func.blocks[last].push(
            None,
            MirOp::Call(
                MirValue::Global(symbol.to_string()),
                vec![value],
                MirType {
                    data_type: DataType::None,
                },
            ),
            loc,
        );
    }

    /// Release the value a global currently holds.
    ///
    /// The global owns it: a local that was moved into the global is not
    /// released on its own any more (the store marks it as escaped), so the
    /// global is the only owner left. A global that is written in a loop
    /// would otherwise leak one value per iteration.
    ///
    /// The release happens after the right-hand side of the assignment was
    /// evaluated, so an assignment that reads the global it writes
    /// (`set g = g + "x"`) still sees the old value.
    pub(crate) fn release_global_value(&mut self, name: &str, ty: &DataType, loc: (usize, usize)) {
        let loaded = self.new_temp();
        let last = self.current_block;
        self.func.blocks[last].push(
            Some(loaded),
            MirOp::Load(
                MirValue::Global(name.to_string()),
                MirType {
                    data_type: ty.clone(),
                },
            ),
            loc,
        );
        let last = self.current_block;
        self.func.blocks[last].push(
            None,
            MirOp::Drop(MirValue::temp(loaded), ownership_of(ty)),
            loc,
        );
    }

    /// True when the value of the expression keeps its holder.
    ///
    /// A value that comes from a global keeps the global: a global is never
    /// released on its own, and the holder that takes the value has to hold
    /// a reference of its own. A value that comes from a parameter of a type
    /// that counts its holders keeps the caller: the caller is still reading
    /// it, and the callee only borrowed it. A value that comes from a field
    /// of a struct keeps the struct.
    ///
    /// A local gives its reference up: the store marks it as escaped, and the
    /// holder that receives the value owns the reference the local had.
    pub(crate) fn value_keeps_its_holder(&self, expr: &Expression) -> bool {
        match expr {
            Expression::Identifier(id) => {
                if self.globals.contains_key(&id.name) {
                    return true;
                }
                match self.vars.get(&id.name) {
                    Some(slot) => self.borrowed_param_slots.contains(slot),
                    None => false,
                }
            }
            Expression::MemberAccess { .. } => true,
            Expression::Ascription { expr, .. } => self.value_keeps_its_holder(expr),
            _ => false,
        }
    }
}

impl MirLower {
    pub(crate) fn lower_statement(&mut self, stmt: &Statement) {
        let loc = statement_location(stmt).to_tuple();
        match stmt {
            Statement::Let {
                name,
                data_type,
                value,
                ..
            } => {
                if self.globals.contains_key(name) {
                    if self.func.blocks.is_empty() {
                        self.func.push_block("entry".to_string());
                    }
                    if let Some(val) = value {
                        let global_ty = self
                            .globals
                            .get(name)
                            .cloned()
                            .unwrap_or_else(|| data_type.clone());
                        let val_ty = extract_data_type(val);
                        let mut v = self.lower_expression(val);
                        if needs_convert(&val_ty, &global_ty) {
                            v = self.emit_convert(v, &val_ty, &global_ty, loc);
                        }
                        // The value moves into the global. A local it came
                        // from must not be released on the way out, or the
                        // global would be left holding freed memory: the
                        // scope-exit walk frees the local, and the global
                        // still points at the same string.
                        //
                        // The sandbox root is what showed it: the root was
                        // read from the runtime into a local and then stored
                        // in a module-level variable, and the local's
                        // release freed the string the global still held.
                        if is_owned_ptr_type(&global_ty) {
                            self.mark_escaped_in_expression(val);
                            // A value that keeps its holder -- the value of a
                            // global, the value a parameter borrows, a field of
                            // a struct -- is not given up by the store. The
                            // global takes a reference of its own, because it
                            // releases the value it holds when it is written
                            // again.
                            if self.value_keeps_its_holder(val) {
                                self.emit_retain_of(&global_ty, v.clone(), loc);
                            }
                        }
                        // The global owns the value it holds, so an
                        // overwrite releases the old one. A global that is
                        // written in a loop would otherwise leak one value
                        // per iteration.
                        if is_owned_ptr_type(&global_ty)
                            && !global_store_reuses_its_own_value(self, val, name)
                        {
                            self.release_global_value(name, &global_ty, loc);
                        }
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            None,
                            MirOp::Store(MirValue::Global(name.clone()), v),
                            loc,
                        );
                    }
                    return;
                }
                if self.func.blocks.is_empty() {
                    self.func.push_block("entry".to_string());
                }
                let last = self.current_block;
                let ptr = self.new_temp();
                self.func.blocks[last].push(
                    Some(ptr),
                    MirOp::Alloca(MirType {
                        data_type: data_type.clone(),
                    }),
                    loc,
                );
                // A declaration can execute repeatedly when it is inside a
                // loop. Initialize owned slots so the first cleanup is safe;
                // later iterations release the previous iteration's value
                // before storing the replacement.
                if is_owned_ptr_type(data_type) {
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        None,
                        MirOp::Store(MirValue::temp(ptr), MirValue::Const(MirConst::None)),
                        loc,
                    );
                }
                self.vars.insert(name.clone(), ptr);
                self.var_types.insert(name.clone(), data_type.clone());
                // Track this slot so scope exit can release it. The rebind path
                // below replaces the entry, since the previous value is released
                // by the rebind itself.
                self.track_owned_local(name, ptr, data_type.clone());

                if let Some(val) = value {
                    if let DataType::Array { element_type, .. } = data_type
                        && let Expression::List { elements, .. } = val
                    {
                        let elem_llvm = llvm_elem_type_str(element_type);
                        for (i, elem) in elements.iter().enumerate() {
                            let elem_val = self.lower_expression(elem);
                            let last = self.current_block;
                            let gep = self.new_temp();
                            self.func.blocks[last].push(
                                Some(gep),
                                MirOp::Gep(
                                    MirValue::temp(ptr),
                                    vec![MirValue::Const(MirConst::Int(i as i64))],
                                    elem_llvm.clone(),
                                ),
                                loc,
                            );
                            self.func.blocks[last].push(
                                None,
                                MirOp::Store(MirValue::temp(gep), elem_val),
                                loc,
                            );
                        }
                        return;
                    }
                    let val_ty = extract_data_type(val);
                    let mut v = self.lower_expression(val);
                    if needs_convert(&val_ty, data_type) {
                        v = self.emit_convert(v, &val_ty, data_type, loc);
                    }
                    // A value of a type with a single owner is moved into the
                    // new binding: the old binding does not own it any more.
                    // The new slot owns it, and the old slot must not release
                    // it as well -- that was the double free.
                    self.mark_moved_source(val, &val_ty, data_type);
                    // `set b = a` aliases the source variable's value; retain it
                    // so the slot owns an independent reference.
                    //
                    // A global is an alias like any other: the global keeps its
                    // own reference, and the alias takes one of its own.
                    // Without the retain, the release of the alias at the end
                    // of its scope freed the value the global still held.
                    if is_owned_ptr_type(data_type) && is_borrow_expression(val) {
                        self.emit_retain_of(data_type, v.clone(), loc);
                    }
                    if is_owned_ptr_type(data_type) {
                        let loaded = self.new_temp();
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            Some(loaded),
                            MirOp::Load(
                                MirValue::temp(ptr),
                                MirType {
                                    data_type: data_type.clone(),
                                },
                            ),
                            loc,
                        );
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            None,
                            MirOp::Drop(MirValue::temp(loaded), ownership_of(data_type)),
                            loc,
                        );
                    }
                    let last = self.current_block;
                    self.func.blocks[last].push(None, MirOp::Store(MirValue::temp(ptr), v), loc);
                }
            }
            Statement::LetTuple { names, value, .. } => {
                let value_type = extract_data_type(value);
                let value_val = self.lower_expression(value);
                let elements = match &value_type {
                    DataType::Tuple { elements } => elements.clone(),
                    _ => vec![DataType::Unknown; names.len()],
                };
                for (index, name) in names.iter().enumerate() {
                    let element_type = elements
                        .get(index)
                        .cloned()
                        .unwrap_or(DataType::Unknown);
                    let extracted = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(extracted),
                        MirOp::ExtractValue(
                            value_val.clone(),
                            value_val.clone(),
                            vec![index],
                        ),
                        loc,
                    );
                    let ptr = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(ptr),
                        MirOp::Alloca(MirType {
                            data_type: element_type.clone(),
                        }),
                        loc,
                    );
                    if is_owned_ptr_type(&element_type) {
                        self.emit_retain_of(&element_type, MirValue::temp(extracted), loc);
                    }
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        None,
                        MirOp::Store(MirValue::temp(ptr), MirValue::temp(extracted)),
                        loc,
                    );
                    self.vars.insert(name.clone(), ptr);
                    self.var_types.insert(name.clone(), element_type.clone());
                    self.track_owned_local(name, ptr, element_type);
                }
            }
            Statement::Assignment { target, value, .. } => {
                // Evaluate the right-hand side *before* releasing the old value:
                // the RHS may borrow the variable being reassigned (`set s = s +
                // "x"`), so dropping first would use freed memory.
                let val_ty = extract_data_type(value);
                let mut v = self.lower_expression(value);
                match target {
                    AssignmentTarget::Variable(name) => {
                        let global_ty = self.globals.get(name).cloned();
                        let target_ty = global_ty.clone().unwrap_or_else(|| {
                            self.var_types
                                .get(name)
                                .cloned()
                                .unwrap_or(DataType::Unknown)
                        });
                        if needs_convert(&val_ty, &target_ty) {
                            v = self.emit_convert(v, &val_ty, &target_ty, loc);
                        }
                        if self.globals.contains_key(name) {
                            // The value moves into the global. A local it came
                            // from must not be released on the way out, or the
                            // global would be left holding freed memory: the
                            // scope-exit walk frees the local, and the global
                            // still points at the same string.
                            //
                            // The walk only runs on a path that returns, so the
                            // bug shows up in a function that stores a string
                            // in a global and then returns — the sandbox root,
                            // for one, which reads as a truncated path the
                            // second time it is asked for.
                            if is_owned_ptr_type(&target_ty) {
                                self.mark_escaped_in_expression(value);
                                // A value that keeps its holder -- the value of
                                // a global, the value a parameter borrows, a
                                // field of a struct -- is not given up by the
                                // store. The global takes a reference of its
                                // own, because it releases the value it holds
                                // when it is written again.
                                if self.value_keeps_its_holder(value) {
                                    self.emit_retain_of(&target_ty, v.clone(), loc);
                                }
                            }
                            // The global owns the value it holds, so an
                            // overwrite releases the old one.
                            //
                            // A call that took the value of the global by
                            // value is the exception: the callee owns it
                            // now, and the storage may come back in the
                            // result. Releasing the old value would free the
                            // very pointer that is about to be stored.
                            if is_owned_ptr_type(&target_ty)
                                && !global_store_reuses_its_own_value(self, value, name)
                            {
                                self.release_global_value(name, &target_ty, loc);
                            }
                            let last = self.current_block;
                            self.func.blocks[last].push(
                                None,
                                MirOp::Store(MirValue::Global(name.clone()), v),
                                loc,
                            );
                        } else if let Some(&ptr) = self.vars.get(name) {
                            // `set v = v` stores the value the slot already
                            // holds. Releasing the old value would free the
                            // value that is about to be stored, and moving it
                            // would leave the slot with nobody to release it.
                            let source_is_target =
                                plain_binding_name(value) == Some(name.as_str());
                            // The slot of a parameter of a type that counts its
                            // holders holds the value of the caller: the callee
                            // borrows it. The release of the old value is
                            // skipped -- the slot is marked as kept -- and the
                            // value the rebind stores belongs to the callee.
                            let borrowed_param = self.borrowed_param_slots.contains(&ptr)
                                && self.kept_slots.contains(&ptr);
                            if !source_is_target {
                                // A value of a type with a single owner is
                                // moved into the binding: the source does not
                                // own it any more, and the slot does.
                                self.mark_moved_source(value, &val_ty, &target_ty);
                            }
                            // `set y = x` aliases another slot's value: retain it
                            // so releasing the old y (and possibly x) is safe.
                            //
                            // A global is an alias like any other: the global
                            // keeps its own reference, and the alias takes one
                            // of its own. Without the retain, the release of
                            // the alias at the end of its scope freed the
                            // value the global still held.
                            if is_owned_ptr_type(&target_ty) && is_borrow_expression(value) {
                                self.emit_retain_of(&target_ty, v.clone(), loc);
                            }
                            // Release the value the slot currently holds (only
                            // for owned pointer types).
                            //
                            // A call that took the value of the slot by value
                            // is the exception: the callee owns it now, and
                            // the storage may come back in the result.
                            // Releasing the old value would free the very
                            // pointer that is about to be stored.
                            let result_reuses_target =
                                collection_call_reuses_assignment_target(value, name);
                            let call_took_the_value =
                                self.call_takes_the_binding_by_value(value, name);
                            if is_owned_ptr_type(&target_ty)
                                && !result_reuses_target
                                && !call_took_the_value
                                && !source_is_target
                                && !self.local_is_escaped(ptr)
                            {
                                let loaded = self.new_temp();
                                let last = self.current_block;
                                self.func.blocks[last].push(
                                    Some(loaded),
                                    MirOp::Load(
                                        MirValue::temp(ptr),
                                        MirType {
                                            data_type: target_ty.clone(),
                                        },
                                    ),
                                    loc,
                                );
                                let last = self.current_block;
                                self.func.blocks[last].push(
                                    None,
                                    MirOp::Drop(MirValue::temp(loaded), ownership_of(&target_ty)),
                                    loc,
                                );
                            }
                            let last = self.current_block;
                            self.func.blocks[last].push(
                                None,
                                MirOp::Store(MirValue::temp(ptr), v),
                                loc,
                            );
                            // The value in the slot is a new one, and it belongs
                            // to the slot: the scope that owns the slot releases
                            // it when the scope ends.
                            //
                            // The value that was in the slot before the rebind
                            // is not released: it was moved away, or a struct
                            // keeps it in one of its fields, and the holder of
                            // it is reading it.
                            //
                            // A rebind that stores the very same value --
                            // `set x = x` -- keeps the marks: that value is
                            // still the one that escaped.
                            if !source_is_target {
                                // A value that a call took over came back with
                                // the result: the collection mutators hand the
                                // same storage back, and the binding owns it
                                // again.
                                self.clear_moved_escape(ptr);
                                // A value that a struct or a global keeps is
                                // still theirs -- unless the slot holds
                                // another value now.
                                if !result_reuses_target {
                                    self.clear_kept_escape(ptr);
                                }
                            }
                            // The rebind above released the previous value, so
                            // this slot now owns the new one and scope exit must
                            // release it.
                            //
                            // Track the slot unconditionally, including for a
                            // collection mutator (`vec::push(v, x)`,
                            // `map::set(m, k, v)`). Such a call returns the SAME
                            // storage with the element added, so the rebind
                            // deliberately did not release the old value — but
                            // the slot still owns that allocation, and scope exit
                            // is the only place left that will release it.
                            //
                            // Not tracking it here was the leak: the binding
                            // tracked, the first `push` released nothing and
                            // cleared the entry, and every later iteration then
                            // had no tracked local at all.
                            self.track_owned_local(name, ptr, target_ty.clone());
                            // A parameter of a type that counts its holders
                            // holds the value of the caller, and the caller
                            // keeps reading it: the release above was skipped
                            // for that reason. The value the rebind stored is
                            // owned by the callee from now on, and it is
                            // released when the call ends.
                            if borrowed_param && !source_is_target {
                                self.track_param_slot_owned(name, ptr, target_ty.clone());
                            }
                        }
                    }
                    AssignmentTarget::Index { target, index } => {
                        let target_type = if let Expression::Identifier(id) = target.as_ref() {
                            self.var_types
                                .get(&id.name)
                                .cloned()
                                .unwrap_or(DataType::Unknown)
                        } else {
                            extract_data_type(target)
                        };
                        // Indexed stores auto-deref references, matching reads.
                        let target_type = match target_type {
                            DataType::Ref { inner } | DataType::RefMut { inner } => *inner,
                            other => other,
                        };
                        let value_type = extract_data_type(value);
                        if lower_index_write(self, target, index, v.clone(), &value_type) {
                            return;
                        }

                        let target_val = self.lower_expression(target);
                        let index_val = self.lower_expression(index);
                        let mut merge_block: Option<usize> = None;

                        match &target_type {
                            DataType::Array { size, .. } => {
                                let last = self.current_block;
                                self.func.blocks[last].push(
                                    None,
                                    MirOp::Call(
                                        MirValue::Global("rt_check_bounds_i64".to_string()),
                                        vec![
                                            index_val.clone(),
                                            MirValue::Const(MirConst::Int(*size as i64)),
                                            MirValue::Const(MirConst::Int(loc.0 as i64)),
                                            MirValue::Const(MirConst::Int(loc.1 as i64)),
                                            MirValue::Const(MirConst::Str(self.filename.clone())),
                                        ],
                                        MirType {
                                            data_type: DataType::None,
                                        },
                                    ),
                                    loc,
                                );
                            }
                            DataType::Vector { .. } | DataType::List => {
                                let len_val = self.emit_collection_len(target_val.clone(), loc);
                                merge_block =
                                    Some(self.emit_bounds_check(index_val.clone(), len_val, loc));
                            }
                            _ => {}
                        }

                        let last = self.current_block;
                        let gep = self.new_temp();
                        let elem_ty = self.get_target_elem_type(target);
                        let adjusted_index =
                            if matches!(target_type, DataType::Vector { .. } | DataType::List) {
                                let elem_size = llvm_type_byte_size(&elem_ty);
                                let header_offset = 8 / elem_size;
                                let adj = self.new_temp();
                                self.func.blocks[last].push(
                                    Some(adj),
                                    MirOp::Add(
                                        index_val.clone(),
                                        MirValue::Const(MirConst::Int(header_offset)),
                                    ),
                                    loc,
                                );
                                MirValue::temp(adj)
                            } else {
                                index_val.clone()
                            };
                        self.func.blocks[last].push(
                            Some(gep),
                            MirOp::Gep(target_val, vec![adjusted_index], elem_ty),
                            loc,
                        );
                        self.func.blocks[last].push(
                            None,
                            MirOp::Store(MirValue::temp(gep), v),
                            loc,
                        );
                        if let Some(cont) = merge_block {
                            let last = self.current_block;
                            self.func.blocks[last].terminator = MirTerminator::Br(cont);
                            self.current_block = cont;
                        }
                    }
                    AssignmentTarget::Dereference { target } => {
                        // `*p = v` is a direct store. The pointer expression
                        // yields the address (an extern declared `:&u32` lowers
                        // to one), so the value is stored straight through it
                        // with no runtime call.
                        let ptr_val = self.lower_expression(target);
                        let pointee = extract_data_type(target);
                        let mut stored = v;
                        let store_ty = pointee_referenced_type(&pointee).unwrap_or(pointee.clone());
                        let val_ty = extract_data_type(value);
                        if needs_convert(&val_ty, &store_ty) {
                            stored = self.emit_convert(stored, &val_ty, &store_ty, loc);
                        }
                        let last = self.current_block;
                        self.func.blocks[last].push(None, MirOp::Store(ptr_val, stored), loc);
                    }
                    AssignmentTarget::Field(path) => {
                        let last = self.current_block;
                        let parts: Vec<&str> = path.splitn(2, '.').collect();
                        if parts.len() == 2 {
                            let var_name = parts[0].to_string();
                            let field_name = parts[1].to_string();
                            let ptr = self.vars.get(&var_name).copied();
                            let var_type = self.var_types.get(&var_name).cloned();
                            if let (Some(ptr), Some(DataType::Tuple { elements })) =
                                (ptr, var_type.clone())
                            {
                                // A tuple field is positional, and the slot
                                // holds the aggregate itself: take the address
                                // of the field and store into it.
                                if let Ok(index) = field_name.parse::<usize>()
                                    && index < elements.len()
                                {
                                    // A tuple does not release its fields
                                    // either: the local that owns the value
                                    // must not release it at the end of the
                                    // scope, or the field would point at
                                    // freed storage.
                                    let element_ty = elements[index].clone();
                                    if is_owned_ptr_type(&element_ty) {
                                        self.mark_escaped_in_expression(value);
                                    }
                                    let gep = self.new_temp();
                                    self.func.blocks[last].push(
                                        Some(gep),
                                        MirOp::Gep(
                                            MirValue::temp(ptr),
                                            vec![
                                                MirValue::Const(MirConst::Int(0)),
                                                MirValue::Const(MirConst::Int(index as i64)),
                                            ],
                                            llvm_type_str(&DataType::Tuple {
                                                elements: elements.clone(),
                                            }),
                                        ),
                                        loc,
                                    );
                                    self.func.blocks[last].push(
                                        None,
                                        MirOp::Store(MirValue::temp(gep), v.clone()),
                                        loc,
                                    );
                                }
                            }
                            if let (Some(ptr), Some(var_type)) = (ptr, var_type)
                                && let DataType::StructNamed(ref struct_name) = var_type
                            {
                                let canonical_name =
                                    crate::types::generics::canonical_instantiation_name(
                                        struct_name,
                                    );
                                let layout_name = if self.struct_types.contains_key(&canonical_name)
                                {
                                    canonical_name
                                } else {
                                    struct_name
                                        .split_once('[')
                                        .map(|(base, _)| base.to_string())
                                        .unwrap_or_else(|| struct_name.clone())
                                };
                                let field_idx =
                                    self.struct_types.get(&layout_name).and_then(|fields| {
                                        fields.iter().position(|(n, _)| n == &field_name)
                                    });
                                if let Some(field_idx) = field_idx {
                                    // A struct does not release its fields: the
                                    // aggregate keeps the pointer it was given
                                    // for as long as it lives. The local that
                                    // owns the value must not release it at the
                                    // end of the scope, or the field would
                                    // point at storage the allocator had
                                    // already given back.
                                    let field_ty = self
                                        .struct_types
                                        .get(&layout_name)
                                        .and_then(|fields| fields.get(field_idx))
                                        .map(|(_, ty)| ty.clone());
                                    if let Some(field_ty) = field_ty
                                        && is_owned_ptr_type(&field_ty)
                                    {
                                        self.mark_escaped_in_expression(value);
                                    }
                                    let data_ptr = self.new_temp();
                                    self.func.blocks[last].push(
                                        Some(data_ptr),
                                        MirOp::Load(
                                            MirValue::temp(ptr),
                                            MirType {
                                                data_type: var_type,
                                            },
                                        ),
                                        loc,
                                    );
                                    let gep = self.new_temp();
                                    self.func.blocks[last].push(
                                        Some(gep),
                                        MirOp::Gep(
                                            MirValue::temp(data_ptr),
                                            vec![
                                                MirValue::Const(MirConst::Int(0)),
                                                MirValue::Const(MirConst::Int(field_idx as i64)),
                                            ],
                                            layout_name,
                                        ),
                                        loc,
                                    );
                                    self.func.blocks[last].push(
                                        None,
                                        MirOp::Store(MirValue::temp(gep), v),
                                        loc,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Statement::Expression(expr) => {
                // `do { body } while cond` is parsed as a call to a synthetic
                // `__do_while` name with two closures: (body statements) and
                // (cond as a `return` expression). Lower it to real control
                // flow instead of emitting an undefined external call.
                if let Expression::Call { name, args, .. } = expr
                    && name == "__do_while"
                    && args.len() == 2
                {
                    let body_stmts: Option<&Vec<Statement>> = match &args[0] {
                        Expression::Closure { body, .. } => Some(body),
                        _ => None,
                    };
                    let cond_expr: Option<&Expression> = match &args[1] {
                        Expression::Closure { body, .. } => match body.first() {
                            Some(Statement::Return(Some(inner))) => Some(inner),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let (Some(body_stmts), Some(cond_expr)) = (body_stmts, cond_expr) {
                        let pre_do_block = self.current_block;

                        let body_block = self.new_block("dowhile_body");
                        let cond_block = self.new_block("dowhile_cond");
                        let end_block = self.new_block("dowhile_end");

                        self.loop_stack.push((cond_block, end_block, self.scope_stack.len()));
                        self.current_block = body_block;

                        for stmt in body_stmts {
                            self.lower_statement(stmt);
                        }
                        self.loop_stack.pop();
                        if matches!(
                            self.func.blocks[self.current_block].terminator,
                            MirTerminator::Unreachable
                        ) {
                            self.func.blocks[self.current_block].terminator =
                                MirTerminator::Br(cond_block);
                        }

                        self.current_block = cond_block;
                        let cond = self.lower_expression(cond_expr);
                        let cond_branch_block = self.current_block;
                        self.func.blocks[cond_branch_block].terminator =
                            MirTerminator::BrCond(cond, body_block, end_block);
                        self.func.blocks[pre_do_block].terminator = MirTerminator::Br(body_block);
                        self.current_block = end_block;
                        return;
                    }
                }
                let lowered = self.lower_expression(expr);
                // A call whose result is thrown away still owns the value it
                // was handed: the callee moved it in, and nobody else takes
                // it out. Releasing the result here keeps the value from
                // leaking -- `vec::push::i64(v, 4)` as a statement moves `v`
                // into the call, and the vector the call answers is the only
                // owner left.
                if let Expression::Call {
                    name,
                    args,
                    data_type,
                    ..
                } = expr
                    && super::stmt::is_unique_owner_type(data_type)
                    && self.call_took_an_owned_value(name, args)
                {
                    self.emit_release(lowered, data_type, loc);
                }
            }
            Statement::Return(val) => {
                let ret_ty = self.func.ret_type.clone();
                let loc = statement_location(&Statement::Return(val.clone())).to_tuple();
                // Convert on the way out, exactly as a `let` with an ascription
                // does. The checker lets an integer widen through a return --
                // `return small()` from a `:i64` function where `small` returns
                // `:u8` -- and every other implicit conversion is materialised
                // during lowering. Returns were the one that was not: the value
                // reached the terminator at its own width and the backend emitted
                // `ret i8` out of an `i64` function, which llc rejected with no
                // source location and nothing pointing at the return.
                //
                // This has to be emit_convert and not a widening in the backend:
                // the backend only sees LLVM type names, which carry no
                // signedness, so it cannot tell 200u8 (which must widen to 200)
                // from a negative i8 (which must widen to -56).
                let v = val.as_ref().map(|e| {
                    // The empty value of a `maybe[T]` is the unit literal, but
                    // the unit literal alone is not a `maybe`: the value only
                    // takes its shape from the type the function answers. A
                    // `return mu` from a `:maybe[T]` function is the empty
                    // value of that type.
                    if matches!(e, Expression::Literal { lit: Literal::None, .. })
                        && matches!(ret_ty, DataType::Maybe { .. })
                    {
                        return self.lower_maybe_none(&ret_ty, loc);
                    }
                    let src_ty = extract_data_type(e);
                    let lowered = self.lower_expression(e);
                    if needs_convert(&src_ty, &ret_ty) {
                        self.emit_convert(lowered, &src_ty, &ret_ty, loc)
                    } else {
                        lowered
                    }
                });
                let v = v.map(|x| self.materialize_array_value(x, &ret_ty, loc));

                // Anything the return expression reaches has escaped to the
                // caller and must not be released here.
                if let Some(expr) = val.as_ref() {
                    self.mark_escaped_in_expression(expr);
                    // A value that keeps its holder -- the value of a global,
                    // the value a parameter borrows, a field of a struct --
                    // does not come with a reference of its own: the holder
                    // keeps the one it has. The value that goes back to the
                    // caller has to carry a reference of its own, because the
                    // caller releases it when its scope ends.
                    //
                    // Without it, the caller released a value it did not own:
                    // the string the caller still held was freed, and the
                    // next read of it answered with the hole the allocator
                    // left behind.
                    if is_shared_owner_type(&ret_ty)
                        && self.value_keeps_its_holder(expr)
                        && let Some(value) = v.as_ref()
                    {
                        self.emit_retain_of(&ret_ty, value.clone(), loc);
                    }
                }

                // Release locals that are still owned here. Without this a
                // function that built a vector and returned a number leaked the
                // vector on every call. A local that *is* the returned value, or
                // that the return expression reaches through, was recorded as
                // escaped above and is skipped — releasing it would free what
                // the caller now owns.
                //
                // Every open frame is released, not just the innermost one. At
                // the top level of a body the innermost frame is the function's
                // own; releasing and popping just that one made the next
                // top-level `return` operate on a scope that no longer existed,
                // which released an already-released local a second time.
                self.release_all_frames();
                // The scopes the function opened are left behind, and the
                // frames they registered with the runtime are given back.
                self.release_unwind_frames();
                // A catcher that is open belongs to a frame that is about to
                // be gone. A later panic would come back to nothing, so the
                // catchers are closed on the way out.
                self.close_open_catchers();

                let last = self.current_block;
                self.func.blocks[last].terminator = MirTerminator::Ret(v);
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond = self.lower_expression(condition);
                let pre_if = self.current_block;

                let then_block = self.new_block("if_then");
                self.current_block = then_block;

                for stmt in then_branch {
                    self.lower_statement(stmt);
                }
                let then_last = self.current_block;

                let else_block = self.new_block("if_else");
                self.current_block = else_block;

                if let Some(else_body) = else_branch {
                    for stmt in else_body {
                        self.lower_statement(stmt);
                    }
                }
                let else_last = self.current_block;

                let end_block = self.new_block("if_end");
                if matches!(
                    self.func.blocks[then_last].terminator,
                    MirTerminator::Unreachable
                ) {
                    self.func.blocks[then_last].terminator = MirTerminator::Br(end_block);
                }
                if matches!(
                    self.func.blocks[else_last].terminator,
                    MirTerminator::Unreachable
                ) {
                    self.func.blocks[else_last].terminator = MirTerminator::Br(end_block);
                }
                self.func.blocks[pre_if].terminator =
                    MirTerminator::BrCond(cond, then_block, else_block);
                self.current_block = end_block;
            }
            Statement::While {
                condition, body, ..
            } => {
                let pre_while_block = self.current_block;

                let cond_block = self.new_block("while_cond");
                self.current_block = cond_block;

                let cond = self.lower_expression(condition);
                // The condition expression may have created intermediate blocks
                // (e.g. division inline). Use the final block as the condition branch source.
                let cond_branch_block = self.current_block;

                let body_block = self.new_block("while_body");
                let end_block = self.new_block("while_end");

                self.loop_stack.push((cond_block, end_block, self.scope_stack.len()));
                self.current_block = body_block;

                // The body is its own scope. A value declared inside it is
                // released when the iteration ends, which is the only place
                // that can happen for a loop building one value per iteration.
                self.begin_scope();
                for stmt in body {
                    self.lower_statement(stmt);
                }
                self.loop_stack.pop();
                // Release this iteration's locals before branching back to the
                // condition, then pop the frame so the next iteration starts
                // from a clean scope while enclosing scopes keep theirs.
                self.end_scope_and_release();
                if matches!(
                    self.func.blocks[self.current_block].terminator,
                    MirTerminator::Unreachable
                ) {
                    self.func.blocks[self.current_block].terminator = MirTerminator::Br(cond_block);
                }

                self.func.blocks[cond_branch_block].terminator =
                    MirTerminator::BrCond(cond, body_block, end_block);
                self.func.blocks[pre_while_block].terminator = MirTerminator::Br(cond_block);
                self.current_block = end_block;
            }
            // `find` is the same iteration as `for` -- bind the element, run
            // the body, let `return` inside it exit early -- with no index to
            // bind. It had no arm of its own and fell through to `_ => {}`, so
            // the body was never lowered and the loop compiled to nothing at
            // all: `find x in [1 2 3] { dasu(x) }` built and linked cleanly and
            // printed nothing.
            Statement::For {
                variable,
                index: _,
                iterable,
                body,
            }
            | Statement::Find {
                variable,
                iterable,
                body,
                ..
            } => {
                // `for` carries an optional index binding; `find` does not.
                let index = match stmt {
                    Statement::For { index, .. } => index.clone(),
                    _ => None,
                };
                // A collection that implements `Iterable` hands out a cursor,
                // and the loop asks the cursor for the items. The collections
                // the language knows (a vector, an array) are read directly.
                let iterable_type = extract_data_type(iterable);
                if let Some(plan) = self.iteration_plan(&iterable_type) {
                    self.lower_iteration_loop(
                        &plan,
                        iterable,
                        variable,
                        index.as_ref(),
                        body,
                        loc,
                    );
                    return;
                }
                let idx_ptr = self.new_temp();

                self.func.blocks[self.current_block].push(
                    Some(idx_ptr),
                    MirOp::Alloca(MirType {
                        data_type: DataType::I64,
                    }),
                    loc,
                );

                let iter_val = self.lower_expression(iterable);

                self.func.blocks[self.current_block].push(
                    None,
                    MirOp::Store(MirValue::temp(idx_ptr), MirValue::Const(MirConst::Int(0))),
                    loc,
                );

                let pre_for_block = self.current_block;
                let cond_block = self.new_block("for_cond");

                let idx_loaded = self.new_temp();
                self.func.blocks[cond_block].push(
                    Some(idx_loaded),
                    MirOp::Load(
                        MirValue::temp(idx_ptr),
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                let len_val = self.new_temp();
                self.func.blocks[cond_block].push(
                    Some(len_val),
                    MirOp::Call(
                        MirValue::Global("rt_list_len".to_string()),
                        vec![iter_val.clone()],
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                let cond = self.new_temp();
                self.func.blocks[cond_block].push(
                    Some(cond),
                    MirOp::ICmp(
                        MirCmp::Lt,
                        MirValue::temp(idx_loaded),
                        MirValue::temp(len_val),
                    ),
                    loc,
                );

                let body_block = self.new_block("for_body");
                let inc_block = self.new_block("for_inc");
                let end_block = self.new_block("for_end");

                self.loop_stack.push((inc_block, end_block, self.scope_stack.len()));
                self.current_block = body_block;

                let elem_ptr = self.new_temp();
                let elem_idx_i64 = self.new_temp();
                let elem_offset_i64 = self.new_temp();
                let elem_idx = self.new_temp();
                self.func.blocks[body_block].push(
                    Some(elem_idx_i64),
                    MirOp::Load(
                        MirValue::temp(idx_ptr),
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                self.func.blocks[body_block].push(
                    Some(elem_offset_i64),
                    MirOp::Add(
                        MirValue::temp(elem_idx_i64),
                        MirValue::Const(MirConst::Int(1)),
                    ),
                    loc,
                );
                self.func.blocks[body_block].push(
                    Some(elem_idx),
                    MirOp::Trunc(
                        MirValue::temp(elem_offset_i64),
                        MirType {
                            data_type: DataType::I32,
                        },
                    ),
                    loc,
                );
                self.func.blocks[body_block].push(
                    Some(elem_ptr),
                    MirOp::Gep(
                        iter_val.clone(),
                        vec![MirValue::temp(elem_idx)],
                        "ptr".to_string(),
                    ),
                    loc,
                );
                let elem_val = self.new_temp();
                self.func.blocks[body_block].push(
                    Some(elem_val),
                    MirOp::Load(
                        MirValue::temp(elem_ptr),
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    ),
                    loc,
                );

                let var_ptr = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(var_ptr),
                    MirOp::Alloca(MirType {
                        data_type: DataType::Unknown,
                    }),
                    loc,
                );
                self.vars.insert(variable.clone(), var_ptr);
                self.var_types.insert(variable.clone(), DataType::Unknown);
                self.func.blocks[self.current_block].push(
                    None,
                    MirOp::Store(MirValue::temp(var_ptr), MirValue::temp(elem_val)),
                    loc,
                );

                if let Some(idx_name) = index {
                    self.vars.insert(idx_name.clone(), idx_ptr);
                    self.var_types.insert(idx_name.clone(), DataType::I64);
                }

                for stmt in body {
                    self.lower_statement(stmt);
                }
                self.loop_stack.pop();

                let last_body = self.current_block;
                let body_terminated = !matches!(
                    self.func.blocks[last_body].terminator,
                    MirTerminator::Unreachable
                );
                if !body_terminated {
                    self.func.blocks[last_body].terminator = MirTerminator::Br(inc_block);
                }

                self.current_block = inc_block;
                let old_idx = self.new_temp();
                self.func.blocks[inc_block].push(
                    Some(old_idx),
                    MirOp::Load(
                        MirValue::temp(idx_ptr),
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                let new_idx = self.new_temp();
                self.func.blocks[inc_block].push(
                    Some(new_idx),
                    MirOp::Add(MirValue::temp(old_idx), MirValue::Const(MirConst::Int(1))),
                    loc,
                );
                self.func.blocks[inc_block].push(
                    None,
                    MirOp::Store(MirValue::temp(idx_ptr), MirValue::temp(new_idx)),
                    loc,
                );
                self.func.blocks[inc_block].terminator = MirTerminator::Br(cond_block);

                self.func.blocks[cond_block].terminator =
                    MirTerminator::BrCond(MirValue::temp(cond), body_block, end_block);
                self.func.blocks[pre_for_block].terminator = MirTerminator::Br(cond_block);
                self.current_block = end_block;
            }
            Statement::Unsafe { body, .. } => {
                for stmt in body {
                    self.lower_statement(stmt);
                }
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                let value_type = extract_data_type(value);
                let match_val = self.lower_expression(value);
                let n = cases.len();

                // Allocate every block up front so that case bodies (which may
                // create their own blocks via if/while/for/nested match) never
                // shift the fixed block indices the chk chain points at.
                let mut chk_blocks = Vec::with_capacity(n);
                for i in 0..n {
                    chk_blocks.push(self.new_block(&format!("stmt_match_chk_{}", i)));
                }
                let mut case_blocks = Vec::with_capacity(n);
                for i in 0..n {
                    case_blocks.push(self.new_block(&format!("stmt_match_case_{}", i)));
                }
                // A guarded arm needs a block of its own for the body: the
                // guard runs in the block of the arm and decides whether the
                // body is entered at all.
                let mut body_blocks: Vec<Option<usize>> = Vec::with_capacity(n);
                for (i, (pattern, _)) in cases.iter().enumerate() {
                    if super::pattern::match_arm_guard(pattern).is_some() {
                        body_blocks.push(Some(self.new_block(&format!("stmt_match_body_{}", i))));
                    } else {
                        body_blocks.push(None);
                    }
                }
                let default_idx = self.new_block("stmt_match_default");
                let end_idx = self.new_block("stmt_match_end");

                self.func.blocks[self.current_block].terminator =
                    MirTerminator::Br(if n > 0 { chk_blocks[0] } else { default_idx });

                // The first pass tests the patterns. Every arm is tested in
                // its own block, and the test decides whether the arm runs.
                for (i, (pattern, _body)) in cases.iter().enumerate() {
                    let chk = chk_blocks[i];
                    let cs = case_blocks[i];
                    let next = if i + 1 < n {
                        chk_blocks[i + 1]
                    } else {
                        default_idx
                    };

                    self.current_block = chk;
                    let condition = self.lower_match_pattern(pattern, &match_val, &value_type, loc);
                    self.func.blocks[chk].terminator = MirTerminator::BrCond(condition, cs, next);
                }

                // The second pass runs the arms. The names of the pattern are
                // bound here, and a guard is evaluated here as well: it may
                // read the names the pattern binds.
                for (i, (pattern, case_body)) in cases.iter().enumerate() {
                    let cs = case_blocks[i];
                    let next = if i + 1 < n {
                        chk_blocks[i + 1]
                    } else {
                        default_idx
                    };
                    self.current_block = cs;
                    let mut bound = std::collections::HashSet::new();
                    self.bind_match_pattern_vars(pattern, &match_val, &value_type, loc, &mut bound);
                    if let Some(guard) = super::pattern::match_arm_guard(pattern) {
                        let guard_value = self.lower_expression(guard);
                        let body = body_blocks[i].expect("a guarded arm always has a body block");
                        self.func.blocks[cs].terminator =
                            MirTerminator::BrCond(guard_value, body, next);
                        self.current_block = body;
                    }
                    for s in case_body {
                        self.lower_statement(s);
                    }
                    if matches!(
                        self.func.blocks[self.current_block].terminator,
                        MirTerminator::Unreachable
                    ) {
                        self.func.blocks[self.current_block].terminator =
                            MirTerminator::Br(end_idx);
                    }
                }

                self.current_block = default_idx;
                for s in default {
                    self.lower_statement(s);
                }
                if matches!(
                    self.func.blocks[self.current_block].terminator,
                    MirTerminator::Unreachable
                ) {
                    self.func.blocks[self.current_block].terminator = MirTerminator::Br(end_idx);
                }

                self.current_block = end_idx;
            }
            Statement::Break => {
                // Everything after this is unreachable on the break path, so the
                // enclosing scope must not release what follows.
                self.block_scope_exit();
                if let Some(&(_, break_target, loop_depth)) = self.loop_stack.last() {
                    // The scopes the loop opened are left behind, and the
                    // frames they registered with the runtime are given back
                    // before the jump.
                    self.release_unwind_frames_to(loop_depth);
                    // A catcher the loop body opened belongs to a frame that
                    // the jump leaves behind.
                    self.close_open_catchers();
                    let last = self.current_block;
                    self.func.blocks[last].terminator = MirTerminator::Br(break_target);
                    // Route any following (unreachable) statements into a fresh
                    // block so they don't get appended to a terminated block.
                    self.current_block = self.new_block("after_break");
                }
            }
            Statement::Continue => {
                self.block_scope_exit();
                if let Some(&(continue_target, _, loop_depth)) = self.loop_stack.last() {
                    self.release_unwind_frames_to(loop_depth);
                    self.close_open_catchers();
                    let last = self.current_block;
                    self.func.blocks[last].terminator = MirTerminator::Br(continue_target);
                    self.current_block = self.new_block("after_continue");
                }
            }
            // `move::(src) to dst` was silently dropped here: it reached the
            // catch-all, so no slot was ever created for `dst` and the borrow
            // checker's binding referred to a name codegen had never defined.
            // The symptom was an llc error, `use of undefined value '@dst'`,
            // pointing at a use *after* a correct move.
            //
            // It lowers like `set dst = src`: the value is shallowly
            // transferred. No destructor is emitted for the source, because
            // there are none anywhere in the lowering -- the borrow checker is
            // what makes the source unusable, so nulling it here would be
            // ceremony for a state the compiler has already proven unreachable.
            Statement::Move { target, value } => {
                let data_type = self
                    .var_types
                    .get(value_name(value))
                    .cloned()
                    .or_else(|| self.var_types.get(target.as_str()).cloned())
                    .unwrap_or(DataType::Unknown);

                if self.globals.contains_key(target) {
                    if self.func.blocks.is_empty() {
                        self.func.push_block("entry".to_string());
                    }
                    let v = self.lower_expression(value);
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        None,
                        MirOp::Store(MirValue::Global(target.clone()), v),
                        loc,
                    );
                    return;
                }

                if self.func.blocks.is_empty() {
                    self.func.push_block("entry".to_string());
                }
                let last = self.current_block;
                let ptr = self.new_temp();
                self.func.blocks[last].push(
                    Some(ptr),
                    MirOp::Alloca(MirType {
                        data_type: data_type.clone(),
                    }),
                    loc,
                );
                self.vars.insert(target.clone(), ptr);
                self.var_types.insert(target.clone(), data_type.clone());

                let mut v = self.lower_expression(value);
                let val_ty = extract_data_type(value);
                if needs_convert(&val_ty, &data_type) {
                    v = self.emit_convert(v, &val_ty, &data_type, loc);
                }
                let last = self.current_block;
                self.func.blocks[last].push(None, MirOp::Store(MirValue::temp(ptr), v), loc);
            }
            // `own::(x) :T` as a statement allocates a box and has nowhere to
            // keep it. Release it immediately instead of leaking the payload.
            Statement::Own { value, inner_type } => {
                let payload = match inner_type {
                    DataType::DynTrait { .. } => value
                        .as_ref()
                        .map(extract_data_type)
                        .unwrap_or(DataType::Unknown),
                    other => other.clone(),
                };
                let ptr = self.lower_box_value(value.as_ref(), &payload, loc);
                self.emit_box_drop(ptr, &payload, loc);
            }
            // `drop::(x)` releases early. The local is marked escaped so the
            // scope exit does not free it a second time.
            Statement::Drop { value } => {
                let ty = extract_data_type(value);
                let ownership = ownership_of(&ty);
                if matches!(ownership, Ownership::Borrowed | Ownership::None) {
                    self.lower_expression(value);
                } else {
                    let lowered = self.lower_expression(value);
                    match &ty {
                        DataType::Box { inner } => self.emit_box_drop(lowered, inner, loc),
                        _ => {
                            let last = self.current_block;
                            self.func.blocks[last].push(None, MirOp::Drop(lowered, ownership), loc);
                        }
                    }
                }
                if let Expression::Identifier(ident) = value {
                    self.mark_local_escaped(&ident.name);
                }
            }
            _ => {}
        }
    }
}

/// The name a move source refers to, when it is a plain identifier.
///
/// `move::(a) to b` moves a binding, so the type has to come from `a`'s slot.
/// A computed source has no name to look up, and the caller's `unwrap_or`
/// covers that.
fn value_name(value: &Expression) -> &str {
    match value {
        Expression::Identifier(id) => id.name.as_str(),
        _ => "",
    }
}

/// The binding a value reads, when the value is a plain binding.
///
/// `set w = v` reads the binding `v`, and a value of a type with a single
/// owner moves that binding into the new one. A computed value reads nothing
/// that has a name of its own.
pub(crate) fn plain_binding_name(value: &Expression) -> Option<&str> {
    match value {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::Ascription { expr, .. } => plain_binding_name(expr),
        _ => None,
    }
}

/// The value an argument carries, when the argument names one.
///
/// A named argument -- `items: value` -- carries the value in a field of its
/// own, and the name of that field is not the name of a binding. The
/// constructors of a struct and of an enum variant are written with named
/// arguments, and the value they are given has to be found through the name.
pub(crate) fn argument_value(argument: &Expression) -> &Expression {
    match argument {
        Expression::NamedArg { value, .. } => value.as_ref(),
        other => other,
    }
}
