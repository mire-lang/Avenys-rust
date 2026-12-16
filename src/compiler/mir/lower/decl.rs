use super::MirLower;
use crate::compiler::mir::*;
use crate::parser::ast::{CaptureMode, DataType, Statement};
use std::collections::{HashMap, HashSet};

fn capture_mode_of(modes: &[(String, CaptureMode)], name: &str) -> CaptureMode {
    modes
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, mode)| *mode)
        .unwrap_or(CaptureMode::Move)
}

impl MirLower {
    pub(crate) fn lower_function_body(&mut self, body: &[Statement]) {
        let entry_id = self.entry_block_id();

        let nparams = self.func.params.len();
        let mut param_list: Vec<(String, DataType, usize)> = Vec::with_capacity(nparams);
        for i in 0..nparams {
            let ptr = self.new_temp();
            param_list.push((
                self.func.params[i].name.clone(),
                self.func.params[i].data_type.clone(),
                ptr,
            ));
        }

        {
            let entry = &mut self.func.blocks[entry_id];
            for (pname, ptype, ptr) in &param_list {
                entry.push(
                    Some(*ptr),
                    MirOp::Alloca(MirType {
                        data_type: ptype.clone(),
                    }),
                    (0, 0),
                );
                self.var_types.insert(pname.clone(), ptype.clone());
            }
            for (pname, _ptype, ptr) in &param_list {
                entry.push(
                    None,
                    MirOp::Store(MirValue::temp(*ptr), MirValue::Param(pname.clone())),
                    (0, 0),
                );
            }
        }
        for (pname, _ptype, ptr) in &param_list {
            self.vars.insert(pname.clone(), *ptr);
        }

        self.begin_scope();
        // A parameter of a type with a single owner -- a vector, a map, a
        // box -- is owned by the callee: the caller moved it into the call.
        // The scope releases it when the function ends, unless the body moved
        // it on: a return, a global, another call by value, or an explicit
        // `drop::` each mark the parameter as escaped.
        for (pname, ptype, ptr) in &param_list {
            if super::stmt::is_unique_owner_type(ptype) {
                self.track_owned_local(pname, *ptr, ptype.clone());
            }
        }
        // A parameter of a type that counts its holders -- a string, an
        // atomic cell -- holds the value of the caller: the callee borrows
        // it, and the caller keeps reading it. The slot must not release
        // that value. A rebind of the parameter would free the string the
        // caller still holds, and the caller read a hole where the string
        // was.
        //
        // The mark says the value in the slot belongs to somebody else, so
        // the rebind leaves it alone. The value a rebind stores is owned by
        // the callee from then on, and the scope releases it when the call
        // ends.
        for (_pname, ptype, ptr) in &param_list {
            if super::stmt::is_shared_owner_type(ptype) {
                self.borrowed_param_slots.insert(*ptr);
                self.kept_slots.insert(*ptr);
            }
        }
        for stmt in body {
            self.lower_statement(stmt);
        }
        // Fall off the end of the body: release whatever is still owned. A body
        // that ends in `return` has already terminated and already released,
        // and its `Ret` terminator is preserved because the release only
        // appends.
        //
        // A block with no terminator of its own falls through — the backend
        // gives it a default return — so the values the scope owns are
        // released there. This is the same reading of `Unreachable` the body
        // of a `catch` uses: the block did not terminate, it ran out.
        let ends_with_terminator = matches!(
            self.func.blocks[self.current_block].terminator,
            MirTerminator::Ret(_)
        );
        if !ends_with_terminator {
            self.end_scope_and_release();
        }
    }

    pub(crate) fn lower_closure_function(
        &mut self,
        params: &[(String, DataType)],
        body: &[Statement],
        return_type: &DataType,
        captures: &[(String, DataType)],
        capture_modes: &[(String, CaptureMode)],
        env_struct_name: &str,
    ) -> String {
        let name = format!("closure_{}", self.closure_counter);
        self.closure_counter += 1;
        let mir_params: Vec<MirParam> = params
            .iter()
            .map(|(n, t)| MirParam {
                name: n.clone(),
                data_type: t.clone(),
            })
            .collect();
        let mut lower = MirLower {
            func: MirFunction::new(name.clone(), mir_params, return_type.clone()),
            next_temp: 0,
            vars: HashMap::new(),
            var_types: HashMap::new(),
            runtime_tier: self.runtime_tier,
            panic_strategy: self.panic_strategy,
            globals: self.globals.clone(),
            struct_types: self.struct_types.clone(),
            enum_types: self.enum_types.clone(),
            enum_payloads: self.enum_payloads.clone(),
            bare_to_qualified: self.bare_to_qualified.clone(),
            function_names: self.function_names.clone(),
            extern_fn_names: self.extern_fn_names.clone(),
            extern_signatures: self.extern_signatures.clone(),
            function_signatures: self.function_signatures.clone(),
            method_map: self.method_map.clone(),
            struct_parents: self.struct_parents.clone(),
            current_impl_type: self.current_impl_type.clone(),
            current_impl_trait: self.current_impl_trait.clone(),
            skill_methods: self.skill_methods.clone(),
            trait_methods: self.trait_methods.clone(),
            current_block: 0,
            loop_stack: Vec::new(),
            closure_functions: Vec::new(),
            // Continues this lowering's numbering rather than restarting it.
            // The body below can define further closures, and starting them at
            // zero made a nested closure collide with the one enclosing it --
            // both were emitted as `closure_0`, and llc rejected the module
            // with "invalid redefinition of function".
            closure_counter: self.closure_counter,
            c_trampolines: Vec::new(),
            c_trampoline_counter: self.c_trampoline_counter,
            filename: self.filename.clone(),
            scope_stack: Vec::new(),
            moved_slots: HashSet::new(),
                    kept_slots: HashSet::new(),
            borrowed_param_slots: HashSet::new(),
            unwind_scopes: Vec::new(),
            next_unwind_scope: 0,
            catch_depth: 0,
        };
        lower.func.noinline = true;
        let entry_id = lower.entry_block_id();
        for (idx, (cap_name, cap_type)) in captures.iter().enumerate() {
            let gep = lower.new_temp();
            lower.func.blocks[entry_id].push(
                Some(gep),
                MirOp::Gep(
                    MirValue::EnvPtr,
                    vec![
                        MirValue::Const(MirConst::Int(0)),
                        MirValue::Const(MirConst::Int(idx as i64)),
                    ],
                    env_struct_name.to_string(),
                ),
                (0, 0),
            );
            let mode = capture_mode_of(capture_modes, cap_name);
            if matches!(mode, CaptureMode::Ref | CaptureMode::RefMut) {
                // The env slot holds a pointer to the outer binding, so the
                // body reads and writes the original rather than a copy.
                let slot_ptr = lower.new_temp();
                lower.func.blocks[entry_id].push(
                    Some(slot_ptr),
                    MirOp::Load(
                        MirValue::temp(gep),
                        MirType {
                            data_type: DataType::Pointer(Box::new(cap_type.clone())),
                        },
                    ),
                    (0, 0),
                );
                lower.vars.insert(cap_name.clone(), slot_ptr);
            } else {
                lower.vars.insert(cap_name.clone(), gep);
            }
            lower.var_types.insert(cap_name.clone(), cap_type.clone());
        }
        lower.lower_function_body(body);
        // Whatever the body consumed is spent, so the next closure lowered here
        // has to continue past it rather than reuse one of its names.
        self.closure_counter = self.closure_counter.max(lower.closure_counter);
        self.c_trampoline_counter = self.c_trampoline_counter.max(lower.c_trampoline_counter);
        self.c_trampolines.extend(lower.c_trampolines.drain(..));
        lower.func.unwind_scopes = lower.unwind_scopes.clone();
        lower.func.body_hash = lower.func.compute_hash();
        self.struct_types.extend(lower.struct_types.drain());
        self.closure_functions.extend(lower.closure_functions);
        self.closure_functions.push(lower.func);
        name
    }

    pub(crate) fn lower_capturing_closure(
        &mut self,
        params: &[(String, DataType)],
        body: &[Statement],
        return_type: &DataType,
        captures: &[(String, DataType)],
        capture_modes: &[(String, CaptureMode)],
    ) -> MirValue {
        let loc = (0, 0);
        let env_struct_name = format!("closure_env_{}", self.closure_counter);
        let env_fields: Vec<(String, DataType)> = captures
            .iter()
            .map(|(n, t)| {
                let mode = capture_mode_of(capture_modes, n);
                let field_type = if matches!(mode, CaptureMode::Ref | CaptureMode::RefMut) {
                    DataType::Pointer(Box::new(t.clone()))
                } else {
                    t.clone()
                };
                (format!("capture_{}", n), field_type)
            })
            .collect();
        self.struct_types
            .insert(env_struct_name.clone(), env_fields);

        let name = self.lower_closure_function(
            params,
            body,
            return_type,
            captures,
            capture_modes,
            &env_struct_name,
        );

        let env_size = (captures.len() as i64) * 8;
        let env_ptr = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(env_ptr),
            MirOp::Call(
                MirValue::Global("rt_closure_env_alloc".to_string()),
                vec![MirValue::Const(MirConst::Int(env_size))],
                MirType {
                    data_type: DataType::Unknown,
                },
            ),
            loc,
        );

        for (idx, (cap_name, cap_type)) in captures.iter().enumerate() {
            let mode = capture_mode_of(capture_modes, cap_name);
            let cap_val = if matches!(mode, CaptureMode::Ref | CaptureMode::RefMut) {
                // Store the address of the outer binding, so the closure sees
                // the live value rather than a snapshot.
                let ptr = self
                    .vars
                    .get(cap_name)
                    .copied()
                    .unwrap_or_else(|| panic!("unknown captured variable '{}'", cap_name));
                MirValue::temp(ptr)
            } else {
                self.load_variable(cap_name, cap_type)
            };
            let gep = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(gep),
                MirOp::Gep(
                    MirValue::temp(env_ptr),
                    vec![
                        MirValue::Const(MirConst::Int(0)),
                        MirValue::Const(MirConst::Int(idx as i64)),
                    ],
                    env_struct_name.clone(),
                ),
                loc,
            );
            self.func.blocks[self.current_block].push(
                None,
                MirOp::Store(MirValue::temp(gep), cap_val),
                loc,
            );
        }

        MirValue::FunctionRef {
            name,
            env: Box::new(MirValue::temp(env_ptr)),
        }
    }

    pub(crate) fn load_variable(&mut self, name: &str, data_type: &DataType) -> MirValue {
        let ptr = self
            .vars
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("unknown captured variable '{}'", name));
        let tmp = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(tmp),
            MirOp::Load(
                MirValue::temp(ptr),
                MirType {
                    data_type: data_type.clone(),
                },
            ),
            (0, 0),
        );
        MirValue::temp(tmp)
    }
}
