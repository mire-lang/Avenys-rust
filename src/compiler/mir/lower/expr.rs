use super::MirLower;
use super::collections::lower_index_read;
use super::stmt::{is_owned_ptr_type, needs_convert};
use super::types::{
    data_type_to_kind, extract_data_type, is_map_or_dict_type, is_trivial_deref,
    llvm_elem_type_str, llvm_type_byte_size, size_of_type,
};
use crate::types::codegen::llvm_type_str;
use crate::avens::config::RuntimeTier;
use crate::compiler::location::expression_location;
use crate::compiler::mir::*;
use crate::parser::ast::{DataType, Expression, Literal};

fn is_float_dt(t: &DataType) -> bool {
    matches!(t, DataType::F32 | DataType::F64)
}

fn is_string_comparison_type(t: &DataType) -> bool {
    match t {
        DataType::Str => true,
        DataType::Ref { inner } | DataType::RefMut { inner } => {
            matches!(inner.as_ref(), DataType::Str)
        }
        _ => false,
    }
}

/// A raw `ptr` is how several Mire helpers return a borrowed string (for
/// example `result::unwrap::str::or`). Comparing one against a string value or
/// literal is a content comparison; comparing two raw pointers stays an
/// address comparison.
fn is_string_comparison(left: &DataType, right: &DataType) -> bool {
    if is_string_comparison_type(left) && is_string_comparison_type(right) {
        return true;
    }
    (matches!(left, DataType::Pointer(_)) && is_string_comparison_type(right))
        || (matches!(right, DataType::Pointer(_)) && is_string_comparison_type(left))
}

/// Returns true if both operands of a binary / or % are integer types
/// (i.e. the operation should be lowered with a div-by-zero check instead of fdiv/frem).
fn is_int_division(left: &Expression, right: &Expression) -> bool {
    let lt = extract_data_type(left);
    let rt = extract_data_type(right);
    !is_float_dt(&lt) && !is_float_dt(&rt)
}

/// True when `expr` evaluates to a freshly allocated managed pointer that this
/// evaluation owns (a string-returning call). Variable/field reads are borrows
/// and array element reads do not retain, so neither is included.
fn concat_operand_is_owned(expr: &Expression) -> bool {
    match expr {
        Expression::Call { data_type, .. } => is_owned_ptr_type(data_type),
        Expression::Ascription { expr, .. } => concat_operand_is_owned(expr),
        _ => false,
    }
}

/// Collects all operands in a string concatenation chain.
/// For `a + b + c + d`, this will return [a, b, c, d] in order.
/// Owned operands (fresh allocations used only by the concat) are recorded in
/// `to_free` so the caller can release them after `Concat` copies their bytes.
fn collect_concat_operands(
    lower: &mut MirLower,
    expr: &Expression,
    operands: &mut Vec<MirValue>,
    to_free: &mut Vec<MirValue>,
) {
    if let Expression::BinaryOp {
        operator,
        left,
        right,
        ..
    } = expr
        && operator == "+"
    {
        let left_ty = extract_data_type(left);
        let right_ty = extract_data_type(right);
        if left_ty == DataType::Str && right_ty == DataType::Str {
            // Recursively collect operands from left and right
            collect_concat_operands(lower, left, operands, to_free);
            collect_concat_operands(lower, right, operands, to_free);
            return;
        }
    }
    // Not a string concat, add the expression as a single operand
    let value = lower.lower_expression(expr);
    if concat_operand_is_owned(expr) && matches!(value, MirValue::Temp(_)) {
        to_free.push(value.clone());
    }
    operands.push(value);
}

impl MirLower {
    /// Emits a call and answers its result.
    ///
    /// A call whose answer is nothing (`DataType::None`) leaves no value
    /// behind: the function returns nothing either.
    pub(crate) fn emit_call_op(
        &mut self,
        callee: MirValue,
        mir_args: Vec<MirValue>,
        data_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let last = self.current_block;
        if matches!(data_type, DataType::None) {
            self.func.blocks[last].push(
                None,
                MirOp::Call(
                    callee,
                    mir_args,
                    MirType {
                        data_type: data_type.clone(),
                    },
                ),
                loc,
            );
            MirValue::Const(MirConst::None)
        } else {
            let result = self.new_temp();
            self.func.blocks[last].push(
                Some(result),
                MirOp::Call(
                    callee,
                    mir_args,
                    MirType {
                        data_type: data_type.clone(),
                    },
                ),
                loc,
            );
            MirValue::temp(result)
        }
    }

    pub(crate) fn lower_call_args(&mut self, name: &str, args: &[Expression]) -> Vec<MirValue> {
        self.lower_call_args_to(name, args, &[])
    }

    /// Lowers the arguments of a call, taking the boundary with C into
    /// account.
    ///
    /// `extern_params` are the arguments the function of C declares, and a
    /// callback among them crosses the boundary as a plain function pointer:
    /// the compiler writes a trampoline with the signature C expects and hands
    /// over its address.
    pub(crate) fn lower_call_args_to(
        &mut self,
        name: &str,
        args: &[Expression],
        extern_params: &[DataType],
    ) -> Vec<MirValue> {
        let needs_wrap = name == "dasu" || name == "print" || name == "str";
        args.iter()
            .enumerate()
            .map(|(index, a)| {
                if let Some(DataType::Closure { params, return_type }) = extern_params.get(index) {
                    return self.lower_c_callback(
                        a,
                        params,
                        return_type,
                        expression_location(a).to_tuple(),
                    );
                }
                let arg_type = extract_data_type(a);
                let lowered = self.lower_expression(a);
                // A function parameter of closure type is passed as a
                // `{ fn_ptr, env_ptr }` value, so a closure written inline as
                // an argument is materialized instead of passing its bare
                // function pointer.
                if matches!(arg_type, DataType::Closure { .. }) {
                    return self.materialize_closure_value(
                        lowered,
                        &arg_type,
                        expression_location(a).to_tuple(),
                    );
                }
                if needs_wrap && is_map_or_dict_type(&arg_type) {
                    let str_result = self.new_temp();
                    let last = self.current_block;
                    let a_loc = expression_location(a).to_tuple();
                    self.func.blocks[last].push(
                        Some(str_result),
                        MirOp::Call(
                            MirValue::Global("rt_dict_to_string".to_string()),
                            vec![lowered],
                            MirType {
                                data_type: DataType::Unknown,
                            },
                        ),
                        a_loc,
                    );
                    MirValue::temp(str_result)
                } else {
                    self.materialize_array_value(
                        lowered,
                        &arg_type,
                        expression_location(a).to_tuple(),
                    )
                }
            })
            .collect()
    }

    /// The parameters of the function a call reaches.
    ///
    /// The externs are part of it: a function of C that takes a value with a
    /// single owner by value takes the value over, exactly as a function of
    /// Mire does. The runtime hands the same storage back (`rt_vecs_push_ptr`
    /// answers the vector it was given), and the program must not release it
    /// twice: the binding the call was handed releases the vector at the end
    /// of its scope, and the binding that holds the result releases it as
    /// well -- one allocation, freed twice, and the runtime said so with
    /// `double free detected in tcache 2`.
    ///
    /// The borrow checker reads the parameter the same way, so the two agree
    /// on which calls move a value.
    pub(crate) fn callee_params(&self, resolved: &str) -> Vec<DataType> {
        if let Some(params) = self.extern_signatures.get(resolved) {
            return params.clone();
        }
        self.function_signatures
            .get(resolved)
            .cloned()
            .unwrap_or_default()
    }

    /// True when the call takes the value of the binding by value.
    ///
    /// A call that receives a value with a single owner -- a vector, a map, a
    /// box -- by value takes it over: the callee owns it from then on, and
    /// the caller must not release it. The storage may come back in the
    /// result -- the runtime hands the same pointer back (`rt_vecs_push_ptr`
    /// answers the vector it was given) -- and the binding that holds the
    /// result owns it again.
    ///
    /// The rule is the signature, and not the name of the function: a list of
    /// names (`vec::push`, `map::set`) covered the collection mutators of the
    /// library and left every other function of C out. A function of C that
    /// takes a vector by value has the same contract as a function of Mire
    /// that does, and the runtime is written against that contract.
    pub(crate) fn call_takes_the_binding_by_value(
        &self,
        expr: &Expression,
        target: &str,
    ) -> bool {
        let Expression::Call { name, args, .. } = expr else {
            return false;
        };
        let params = self.callee_params(&self.resolve_call_name(name));
        for (index, arg) in args.iter().enumerate() {
            let Some(param_ty) = params.get(index) else {
                continue;
            };
            if !super::stmt::is_unique_owner_type(param_ty) {
                continue;
            }
            if super::stmt::plain_binding_name(arg) == Some(target) {
                return true;
            }
        }
        false
    }

    /// Record the arguments of a call that the callee takes over.
    ///
    /// A parameter of a type with a single owner -- a vector, a map, a box
    /// -- takes the value over when the argument is passed by value. The
    /// caller must not release it after the call: the callee owns it now.
    ///
    /// `offset` is the index of the first argument in the parameters: a
    /// method takes its receiver as the first parameter.
    pub(crate) fn mark_moved_call_args(
        &mut self,
        params: &[DataType],
        args: &[Expression],
        offset: usize,
    ) {
        for (index, arg) in args.iter().enumerate() {
            let Some(param_ty) = params.get(index + offset) else {
                continue;
            };
            self.mark_moved_argument(arg, param_ty);
        }
    }

    /// The types of the fields a constructor stores, when the call is one.
    ///
    /// A constructor allocates the aggregate and stores the pointers it is
    /// given into it. The types of the fields say which of those pointers
    /// are owned values, and an owned value must not be released while the
    /// aggregate is alive.
    ///
    /// A function that *answers* a struct is not the constructor of that
    /// struct: the call names a different symbol, and the values it takes
    /// are its own.
    pub(crate) fn constructor_field_types(
        &self,
        resolved: &str,
        data_type: &DataType,
    ) -> Option<Vec<DataType>> {
        let DataType::StructNamed(name) = data_type else {
            return None;
        };
        let canonical = crate::types::generics::canonical_instantiation_name(name);
        let symbol = crate::types::generics::sanitize_aggregate_symbol(&canonical);
        if resolved != symbol && resolved != canonical {
            return None;
        }
        let fields = self
            .struct_types
            .get(&canonical)
            .or_else(|| self.struct_types.get(name))?;
        Some(fields.iter().map(|(_, ty)| ty.clone()).collect())
    }

    /// Record that the values a constructor stores must not be released here.
    ///
    /// The aggregate holds the pointers it was given, and it lives as long
    /// as the program needs it. The local that holds one of those values
    /// must not release it at the end of its scope: the aggregate would
    /// point at storage the allocator had already given back, and the
    /// program would read freed memory.
    ///
    /// The values are *escaped* and not moved. A struct is a value, and a
    /// value may be copied -- `set other = bundle` copies the aggregate,
    /// and so does a call that takes the struct by value -- so the
    /// constructor cannot be the one owner of the values it stores. The
    /// local keeps them, and the scope does not release them.
    ///
    /// The cost is that the values are not released at all. The ownership
    /// documentation says so, and it is the honest description of what the
    /// compiler does with a struct field today.
    pub(crate) fn mark_constructor_arguments_escaped(
        &mut self,
        resolved: &str,
        data_type: &DataType,
        args: &[Expression],
    ) {
        let Some(field_types) = self.constructor_field_types(resolved, data_type) else {
            return;
        };
        for (index, arg) in args.iter().enumerate() {
            let Some(field_ty) = field_types.get(index) else {
                continue;
            };
            if !super::stmt::is_owned_ptr_type(field_ty) {
                continue;
            }
            // The constructor of a struct is written with named fields:
            // `(Point x: local, y: 0)`. The value is behind the name of the
            // field, and the name of the field is not the name of a binding.
            //
            // The owner of the value was not found through the name, and the
            // scope-exit walk freed the vector the aggregate had just stored:
            // the field read back a length of -3446151004848836529.
            let Some(name) =
                super::stmt::plain_binding_name(super::stmt::argument_value(arg))
            else {
                continue;
            };
            // A global is never released, so there is nothing to escape.
            if self.globals.contains_key(name) || !self.vars.contains_key(name) {
                continue;
            }
            self.mark_local_escaped(name);
        }
    }

    /// Record that the values an enum variant stores must not be released here.
    ///
    /// The same as [`Self::mark_constructor_arguments_escaped`], for the
    /// variant of an enum: the tagged aggregate holds the pointers it was
    /// given, and the local that holds them must not release them.
    pub(crate) fn mark_enum_payloads_escaped(
        &mut self,
        enum_name: &str,
        variant_name: &str,
        payloads: &[Expression],
    ) {
        let variant_full = format!(
            "{}.{}",
            crate::types::generics::canonical_instantiation_name(enum_name),
            variant_name
        );
        let Some(payload_types) = self
            .enum_payloads
            .get(&variant_full)
            .map(|fields| fields.iter().map(|(_, ty)| ty.clone()).collect::<Vec<_>>())
        else {
            return;
        };
        for (index, payload) in payloads.iter().enumerate() {
            let Some(payload_ty) = payload_types.get(index) else {
                continue;
            };
            if !super::stmt::is_owned_ptr_type(payload_ty) {
                continue;
            }
            // The payload of a variant is written with a named argument as
            // well: `(State.Done value: local)`.
            let Some(name) =
                super::stmt::plain_binding_name(super::stmt::argument_value(payload))
            else {
                continue;
            };
            if self.globals.contains_key(name) || !self.vars.contains_key(name) {
                continue;
            }
            self.mark_local_escaped(name);
        }
    }

    /// Record one argument as moved into the call.
    ///
    /// The parameter decides whether the callee takes the value over, and not
    /// the argument: the same storage reaches a function as a vector by value
    /// -- and the callee owns it -- or as a raw pointer -- and the program
    /// keeps the ownership. A parameter of a type with a single owner is the
    /// only one that takes the value over.
    ///
    /// The borrow checker reads the parameter the same way, so the two agree
    /// on which calls move a value.
    fn mark_moved_argument(&mut self, arg: &Expression, param_ty: &DataType) {
        // A parameter that borrows the value leaves the ownership with the
        // caller: the callee only reads it, or writes through it. A raw
        // pointer does the same: the callee reads the storage through it.
        if !super::stmt::is_unique_owner_type(param_ty) {
            return;
        }
        let Some(name) = super::stmt::plain_binding_name(arg) else {
            return;
        };
        let arg_ty = extract_data_type(arg);
        self.mark_moved_binding(name, &arg_ty);
    }

    /// Record the binding a value reads as moved into its new owner.
    ///
    /// A value of a type with a single owner -- a vector, a map, a box --
    /// has one owner at a time. `set w = v` hands the value to `w`, so `v`
    /// must not release it as well: that was the double free.
    ///
    /// The move needs an owner on the other side: `set raw = (v :ptr)` only
    /// reads the vector, and the binding keeps it.
    pub(crate) fn mark_moved_source(
        &mut self,
        value: &Expression,
        val_ty: &DataType,
        target_ty: &DataType,
    ) {
        if !super::stmt::is_unique_owner_type(target_ty) {
            return;
        }
        let Some(name) = super::stmt::plain_binding_name(value) else {
            return;
        };
        self.mark_moved_binding(name, val_ty);
    }

    /// Record a binding as moved: its value belongs to somebody else now.
    pub(crate) fn mark_moved_binding(&mut self, name: &str, arg_ty: &DataType) {
        // A global is never released, so there is nothing to move.
        if self.globals.contains_key(name) {
            return;
        }
        // Only a value with a single owner is moved. A string and an atomic
        // cell count their holders, so two bindings may hold the same one.
        if !super::stmt::is_unique_owner_type(arg_ty) {
            return;
        }
        // A name that is not a local of this function has no owner here.
        if !self.vars.contains_key(name) {
            return;
        }
        self.mark_local_moved(name);
    }

    /// Lowers a callback that crosses the boundary with C.
    ///
    /// C holds a plain function pointer, and a function pointer carries no
    /// environment: the trampoline is the bridge. It has the signature C
    /// expects and calls the function of Mire behind it with an empty
    /// environment, which is what a function of the program has.
    fn lower_c_callback(
        &mut self,
        arg: &Expression,
        params: &[DataType],
        return_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let target = match arg {
            // A reference to a function of the program.
            Expression::Identifier(ident) => self.resolve_function_ref_name(&ident.name),
            // A closure written inline: its code is a function of its own.
            // The type checker has refused a closure that captures something,
            // so the function is written without an environment.
            Expression::Closure {
                params: closure_params,
                body,
                return_type: closure_return,
                capture,
                capture_modes,
            } => {
                let name = self.lower_closure_function(
                    closure_params,
                    body,
                    closure_return,
                    capture,
                    capture_modes,
                    "closure_env_callback",
                );
                Some(name)
            }
            _ => None,
        };
        let Some(target) = target else {
            // The type checker has refused everything else already. A value
            // that reaches here is passed as it is, and the code generator
            // reports the mismatch.
            return self.lower_expression(arg);
        };
        let symbol = format!("mire_cb_tramp_{}", self.c_trampoline_counter);
        self.c_trampoline_counter += 1;
        self.c_trampolines.push(MirCTrampoline {
            symbol: symbol.clone(),
            target,
            params: params.to_vec(),
            return_type: return_type.clone(),
        });
        let _ = loc;
        MirValue::Global(symbol)
    }

    /// A closure value is a `{ fn_ptr, env_ptr }` pair. When a closure is
    /// written inline as an argument, lowering has produced the pair directly;
    /// it is stored and loaded so the call passes it by value, the way the
    /// callee's parameter slot expects.
    pub(crate) fn materialize_closure_value(
        &mut self,
        v: MirValue,
        ty: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        if !matches!(v, MirValue::FunctionRef { .. }) {
            return v;
        }
        let slot = self.new_temp();
        let last = self.current_block;
        self.func.blocks[last].push(
            Some(slot),
            MirOp::Alloca(MirType {
                data_type: ty.clone(),
            }),
            loc,
        );
        self.func.blocks[last].push(None, MirOp::Store(MirValue::temp(slot), v), loc);
        let loaded = self.new_temp();
        self.func.blocks[last].push(
            Some(loaded),
            MirOp::Load(
                MirValue::temp(slot),
                MirType {
                    data_type: ty.clone(),
                },
            ),
            loc,
        );
        MirValue::temp(loaded)
    }

    /// A function used as a value is a `{ fn_ptr, env_ptr }` pair, the same
    /// shape a closure has. A function the program declares has no captured
    /// environment, so the second word is null.
    ///
    /// The pair is materialized (stored and loaded) so the value can be
    /// stored in a slot, handed to another function and called like any other
    /// closure value.
    pub(crate) fn materialize_function_value(
        &mut self,
        name: &str,
        loc: (usize, usize),
    ) -> MirValue {
        let pair_type = DataType::Closure {
            params: Vec::new(),
            return_type: Box::new(DataType::Unknown),
        };
        let slot = self.new_temp();
        let last = self.current_block;
        self.func.blocks[last].push(
            Some(slot),
            MirOp::Alloca(MirType {
                data_type: pair_type.clone(),
            }),
            loc,
        );
        self.func.blocks[last].push(
            None,
            MirOp::Store(
                MirValue::temp(slot),
                MirValue::FunctionRef {
                    name: name.to_string(),
                    env: Box::new(MirValue::Const(MirConst::None)),
                },
            ),
            loc,
        );
        let loaded = self.new_temp();
        self.func.blocks[last].push(
            Some(loaded),
            MirOp::Load(
                MirValue::temp(slot),
                MirType {
                    data_type: pair_type,
                },
            ),
            loc,
        );
        MirValue::temp(loaded)
    }

    /// Array expressions lower to a POINTER to the array in memory, but function
    /// signatures take arrays by value (`[N x T]`). Materialize the value with a
    /// Load so the caller passes a by-value array matching the callee's signature.
    pub(crate) fn materialize_array_value(
        &mut self,
        v: MirValue,
        ty: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        if !matches!(ty, DataType::Array { .. }) {
            return v;
        }
        let is_call_result = if let MirValue::Temp(id) = v {
            self.func.blocks[self.current_block]
                .insts
                .last()
                .is_some_and(|inst| inst.result == Some(id) && matches!(inst.op, MirOp::Call(..)))
        } else {
            false
        };
        if is_call_result {
            return v;
        }
        let loaded = self.new_temp();
        let last = self.current_block;
        self.func.blocks[last].push(
            Some(loaded),
            MirOp::Load(
                v,
                MirType {
                    data_type: ty.clone(),
                },
            ),
            loc,
        );
        MirValue::temp(loaded)
    }

    /// Allocate a payload on the runtime heap and return the box pointer.
    ///
    /// `own::(x) :T`, `x :box` and a `box`-typed construction all lower here.
    /// The allocation is the only hidden cost of a box, which is why the
    /// language makes it explicit. `value` is `None` for `own::() :T`, which
    /// allocates the payload slot without initialising it.
    pub(crate) fn lower_box_value(
        &mut self,
        value: Option<&Expression>,
        payload: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let size = size_of_type(payload, &self.struct_types).max(1);
        let ptr = self.new_temp();
        let block = self.current_block;
        self.func.blocks[block].push(
            Some(ptr),
            MirOp::Call(
                MirValue::FunctionRef {
                    name: "rt_alloc".to_string(),
                    env: Box::new(MirValue::Const(MirConst::None)),
                },
                vec![MirValue::Const(MirConst::Int(size))],
                MirType {
                    data_type: DataType::Pointer(Box::new(payload.clone())),
                },
            ),
            loc,
        );
        if let Some(value) = value {
            let mut lowered = self.lower_expression(value);
            let value_ty = extract_data_type(value);
            if needs_convert(&value_ty, payload) {
                lowered = self.emit_convert(lowered, &value_ty, payload, loc);
            }
            let block = self.current_block;
            self.func.blocks[block].push(
                None,
                MirOp::Store(MirValue::temp(ptr), lowered),
                loc,
            );
        }
        MirValue::temp(ptr)
    }

    /// Release a value the program owns.
    ///
    /// The release is the one the scope exit would do: a box releases the
    /// payload it owns, and every other owned pointer is handed to the
    /// destructor of its kind.
    pub(crate) fn emit_release(
        &mut self,
        value: MirValue,
        ty: &DataType,
        loc: (usize, usize),
    ) {
        match ty {
            DataType::Box { inner } => self.emit_box_drop(value, inner, loc),
            _ => {
                let ownership = super::stmt::ownership_of(ty);
                if matches!(
                    ownership,
                    Ownership::Borrowed | Ownership::None | Ownership::Atomic
                ) {
                    return;
                }
                let last = self.current_block;
                self.func.blocks[last].push(None, MirOp::Drop(value, ownership), loc);
            }
        }
    }

    /// True when a call takes a value with a single owner over.
    ///
    /// The value is moved into the call when the parameter takes it by
    /// value, and the callee owns it from then on.
    pub(crate) fn call_took_an_owned_value(&mut self, name: &str, args: &[Expression]) -> bool {
        let resolved = self.resolve_call_name(name);
        let params = self.callee_params(&resolved);
        if params.is_empty() {
            return false;
        }
        for (index, arg) in args.iter().enumerate() {
            let Some(param_ty) = params.get(index) else {
                continue;
            };
            if matches!(param_ty, DataType::Ref { .. } | DataType::RefMut { .. }) {
                continue;
            }
            let Some(binding) = super::stmt::plain_binding_name(arg) else {
                continue;
            };
            let arg_ty = extract_data_type(arg);
            if !super::stmt::is_unique_owner_type(&arg_ty) {
                continue;
            }
            if self.globals.contains_key(binding) || !self.vars.contains_key(binding) {
                continue;
            }
            return true;
        }
        false
    }

    /// Release a box and the payload it owns.
    ///
    /// The payload goes first when it owns something of its own — a string, a
    /// vector, a map or another box. The box owns what it holds, so leaving
    /// the scope has to release the whole chain and not only the block of
    /// memory the box itself is. A box of a plain value (an integer, a
    /// struct) releases only the block.
    pub(crate) fn emit_box_drop(
        &mut self,
        box_value: MirValue,
        inner: &DataType,
        loc: (usize, usize),
    ) {
        let ownership = super::stmt::ownership_of(inner);
        match ownership {
            Ownership::Box => {
                if let DataType::Box { inner: nested } = inner {
                    let payload = self.new_temp();
                    let block = self.current_block;
                    self.func.blocks[block].push(
                        Some(payload),
                        MirOp::Load(
                            box_value.clone(),
                            MirType {
                                data_type: inner.clone(),
                            },
                        ),
                        loc,
                    );
                    self.emit_box_drop(MirValue::temp(payload), nested, loc);
                }
            }
            Ownership::ManagedString | Ownership::List | Ownership::VectorOfStrings
            | Ownership::Dict => {
                let payload = self.new_temp();
                let block = self.current_block;
                self.func.blocks[block].push(
                    Some(payload),
                    MirOp::Load(
                        box_value.clone(),
                        MirType {
                            data_type: inner.clone(),
                        },
                    ),
                    loc,
                );
                self.func.blocks[block].push(None, MirOp::Drop(MirValue::temp(payload), ownership), loc);
            }
            Ownership::Atomic => {
                // The cell is a lock and a payload. The payload of a cell is
                // a plain number, so there is nothing of its own to release
                // before the cell itself goes away.
            }
            Ownership::Borrowed | Ownership::None => {}
        }
        let block = self.current_block;
        self.func.blocks[block].push(None, MirOp::Drop(box_value, Ownership::Box), loc);
    }

    pub(crate) fn lower_expression(&mut self, expr: &Expression) -> MirValue {
        let loc = expression_location(expr).to_tuple();
        match expr {
            Expression::Ascription {
                expr: inner,
                target,
                ..
            } => {
                if let DataType::Box { inner: payload } = target {
                    // A value already on the heap is a handle copy, not a new
                    // allocation: `b :box` must not box the box.
                    if matches!(extract_data_type(inner), DataType::Box { .. }) {
                        return self.lower_expression(inner);
                    }
                    let inferred = extract_data_type(inner);
                    let payload = if **payload == DataType::Unknown {
                        inferred
                    } else {
                        (**payload).clone()
                    };
                    return self.lower_box_value(Some(inner), &payload, loc);
                }
                // The unit literal is the empty `maybe`: it has no payload to
                // carry, so it fits a `maybe[T]` whatever the payload type is.
                if matches!(
                    &**inner,
                    Expression::Literal {
                        lit: Literal::None,
                        ..
                    }
                ) && matches!(target, DataType::Maybe { .. })
                {
                    return self.lower_maybe_none(target, loc);
                }
                let val = self.lower_expression(inner);
                let inner_ty = extract_data_type(inner);
                if inner_ty != DataType::Unknown && inner_ty != *target {
                    return self.emit_convert(val, &inner_ty, target, loc);
                }
                val
            }
            Expression::Box { value, data_type } => {
                let payload = match data_type {
                    DataType::Box { inner } if **inner != DataType::Unknown => (**inner).clone(),
                    _ => extract_data_type(value),
                };
                self.lower_box_value(Some(value), &payload, loc)
            }
            Expression::Literal { lit, .. } => {
                let expr_ty = extract_data_type(expr);
                // Special handling for None literal when target is Maybe[T]
                if matches!(lit, Literal::None) && matches!(&expr_ty, DataType::Maybe { inner: _ })
                {
                    return self.lower_maybe_none(&expr_ty, loc);
                }
                let val = self.lower_literal(lit);
                let natural = crate::types::unify::literal_type(lit);
                if expr_ty != DataType::Unknown && expr_ty != natural {
                    return self.emit_convert(val, &natural, &expr_ty, loc);
                }
                val
            }
            Expression::Identifier(id) => {
                if let Some(&ptr) = self.vars.get(&id.name) {
                    let ty = self
                        .var_types
                        .get(&id.name)
                        .cloned()
                        .unwrap_or(DataType::Unknown);
                    if matches!(&ty, DataType::Array { .. }) {
                        return MirValue::temp(ptr);
                    }
                    let loaded = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(loaded),
                        MirOp::Load(
                            MirValue::temp(ptr),
                            MirType {
                                data_type: ty.clone(),
                            },
                        ),
                        loc,
                    );
                    let loaded_val = MirValue::temp(loaded);
                    if id.data_type != DataType::Unknown && id.data_type != ty {
                        return self.emit_convert(loaded_val, &ty, &id.data_type, loc);
                    }
                    loaded_val
                } else if let Some(gty) = self.globals.get(&id.name) {
                    let gty = gty.clone();
                    let loaded = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(loaded),
                        MirOp::Load(
                            MirValue::Global(id.name.clone()),
                            MirType {
                                data_type: gty.clone(),
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(loaded)
                } else if let Some(function_name) = self.resolve_function_ref_name(&id.name) {
                    // A reference to a function is a function value: a code
                    // pointer with an empty environment.
                    self.materialize_function_value(&function_name, loc)
                } else {
                    MirValue::Global(id.name.clone())
                }
            }
            Expression::BinaryOp {
                operator,
                left,
                right,
                data_type,
                ..
            } => {
                // An operator is the call of a method of a skill. A type of
                // the program may implement the skill of the operator, and
                // then the operator reaches that implementation instead of
                // the arithmetic of the machine.
                if let Some(call) = self.lower_lang_item_binary(operator, left, right, data_type, loc)
                {
                    return call;
                }
                // String concatenation: build the whole flattened operand chain
                // lazily. Lowering left/right eagerly below would evaluate every
                // operand a second time (dead temporaries) and leak intermediate
                // strings; the flattened `Concat` is the single evaluation point.
                if operator == "+"
                    && extract_data_type(left) == DataType::Str
                    && extract_data_type(right) == DataType::Str
                {
                    let result = self.new_temp();
                    let mut operands = Vec::new();
                    let mut to_free = Vec::new();
                    collect_concat_operands(self, left, &mut operands, &mut to_free);
                    collect_concat_operands(self, right, &mut operands, &mut to_free);
                    let last = self.current_block;
                    self.func.blocks[last].push(Some(result), MirOp::Concat(operands), loc);
                    // `Concat` copies the operand bytes, so fresh operand
                    // allocations can be released immediately.
                    for operand in to_free {
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            None,
                            MirOp::Drop(operand, Ownership::ManagedString),
                            loc,
                        );
                    }
                    return MirValue::temp(result);
                }

                // `str` and raw `ptr` share an LLVM representation, but not
                // comparison semantics. Preserve the source-level string type
                // here so equal strings allocated independently still compare
                // by content; generic pointer comparisons remain address-based.
                if matches!(operator.as_str(), "==" | "!=")
                    && is_string_comparison(&extract_data_type(left), &extract_data_type(right))
                {
                    let lower_string_operand = |this: &mut Self, expr: &Expression| {
                        // A borrowed string parameter already is the string
                        // pointer at the ABI boundary. Identifier lowering
                        // normally loads from its variable slot, which would
                        // interpret the first eight text bytes as a pointer.
                        if matches!(
                            extract_data_type(expr),
                            DataType::Ref { inner } | DataType::RefMut { inner }
                                if matches!(inner.as_ref(), DataType::Str)
                        ) && let Expression::Identifier(identifier) = expr
                            && this
                                .func
                                .params
                                .iter()
                                .any(|parameter| parameter.name == identifier.name)
                        {
                            return MirValue::Param(identifier.name.clone());
                        }
                        this.lower_expression(expr)
                    };
                    let l = lower_string_operand(self, left);
                    let r = lower_string_operand(self, right);
                    let compared = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(compared),
                        MirOp::Call(
                            MirValue::Global("strcmp".to_string()),
                            vec![l, r],
                            MirType {
                                data_type: DataType::I32,
                            },
                        ),
                        loc,
                    );
                    let result = self.new_temp();
                    let comparison = if operator == "==" {
                        MirCmp::Eq
                    } else {
                        MirCmp::Ne
                    };
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(result),
                        MirOp::ICmp(
                            comparison,
                            MirValue::temp(compared),
                            MirValue::Const(MirConst::Int(0)),
                        ),
                        loc,
                    );
                    return MirValue::temp(result);
                }

                let l = self.lower_expression(left);
                let r = self.lower_expression(right);

                // Inline integer division/remainder: check div-by-zero + overflow at MIR level
                // instead of calling rt_div_i64/rt_rem_i64. Float division is untouched.
                if (operator == "/" || operator == "%") && is_int_division(left, right) {
                    let pre_check = self.current_block;

                    // Panic message (resolved from the operator)
                    let panic_msg = if operator == "/" {
                        "division by zero"
                    } else {
                        "remainder by zero"
                    };

                    // Create blocks: div_ok, div_panic, div_cont
                    let ok_block = self.new_block("div_ok");
                    let panic_block = self.new_block("div_panic");
                    let cont_block = self.new_block("div_cont");

                    // Check: r == 0
                    let is_zero = self.new_temp();
                    self.func.blocks[pre_check].push(
                        Some(is_zero),
                        MirOp::ICmp(MirCmp::Eq, r.clone(), MirValue::Const(MirConst::Int(0))),
                        loc,
                    );
                    self.func.blocks[pre_check].terminator =
                        MirTerminator::BrCond(MirValue::temp(is_zero), panic_block, ok_block);

                    // Panic block: for runtime none, just unreachable; otherwise call rt_panic_loc
                    self.current_block = panic_block;
                    if matches!(self.runtime_tier, RuntimeTier::None) {
                        self.func.blocks[panic_block].terminator = MirTerminator::Unreachable;
                    } else {
                        self.func.blocks[panic_block].push(
                            None,
                            MirOp::Call(
                                MirValue::Global("rt_panic_loc".to_string()),
                                vec![
                                    MirValue::Const(MirConst::Str(panic_msg.to_string())),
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
                        self.func.blocks[panic_block].terminator = MirTerminator::Unreachable;
                    }

                    // OK block: native sdiv/srem
                    self.current_block = ok_block;
                    let result = self.new_temp();
                    let op = if operator == "/" {
                        MirOp::SDiv(l, r)
                    } else {
                        MirOp::SRem(l, r)
                    };
                    self.func.blocks[ok_block].push(Some(result), op, loc);
                    self.func.blocks[ok_block].terminator = MirTerminator::Br(cont_block);

                    // Continue block: result is available here
                    self.current_block = cont_block;
                    // The result of an integer division is an integer, but the
                    // expression may have been ascribed another type - the
                    // parser records the ascription in the operator's own type
                    // slot - so the value has to be converted before it is
                    // stored in a slot of that type.
                    return self.narrow_arithmetic_result(
                        MirValue::temp(result),
                        operator,
                        left,
                        right,
                        data_type,
                        loc,
                    );
                }

                let result = self.new_temp();
                let mir_op = match operator.as_str() {
                    "+" => MirOp::Add(l, r),
                    "-" => MirOp::Sub(l, r),
                    "*" => MirOp::Mul(l, r),
                    "/" => MirOp::SDiv(l, r),
                    "%" => MirOp::SRem(l, r),
                    "==" => MirOp::ICmp(MirCmp::Eq, l, r),
                    "!=" => MirOp::ICmp(MirCmp::Ne, l, r),
                    "<" => MirOp::ICmp(MirCmp::Lt, l, r),
                    "<=" => MirOp::ICmp(MirCmp::Le, l, r),
                    ">" => MirOp::ICmp(MirCmp::Gt, l, r),
                    ">=" => MirOp::ICmp(MirCmp::Ge, l, r),
                    "&&" => MirOp::And(l, r),
                    "||" => MirOp::Or(l, r),
                    "&" => MirOp::BitAnd(l, r),
                    "|" => MirOp::BitOr(l, r),
                    "^" => MirOp::Xor(l, r),
                    "<<" => MirOp::Shl(l, r),
                    ">>" => MirOp::Shr(l, r),
                    _ => MirOp::Add(l, r),
                };
                let last = self.current_block;
                self.func.blocks[last].push(Some(result), mir_op, loc);
                self.narrow_arithmetic_result(
                    MirValue::temp(result),
                    operator,
                    left,
                    right,
                    data_type,
                    loc,
                )
            }
            Expression::Call { name, args, .. }
                if name == "map.get.i64"
                    && args.len() == 2
                    && matches!(
                        &args[1],
                        Expression::Call { name, args, .. }
                            if name == "str.concat.literal.i64"
                                && args.len() == 2
                                && matches!(extract_data_type(&args[1]), DataType::I64)
                    ) =>
            {
                let Expression::Call { args: key_args, .. } = &args[1] else {
                    unreachable!("guard matched a literal integer key call");
                };
                let map = self.lower_expression(&args[0]);
                let prefix = self.lower_expression(&key_args[0]);
                let value = self.lower_expression(&key_args[1]);
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::Global("rt_maps_get_i64_literal".to_string()),
                        vec![map, prefix, value],
                        MirType { data_type: DataType::I64 },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. }
                if name == "str.push.str"
                    && args.len() == 2
                    && matches!(
                        &args[1],
                        Expression::Call { name, args, .. }
                            if name == "str.concat.literal.i64"
                                && args.len() == 2
                                && matches!(extract_data_type(&args[1]), DataType::I64)
                    ) =>
            {
                let Expression::Call { args: suffix_args, .. } = &args[1] else {
                    unreachable!("guard matched a literal integer suffix call");
                };
                let value = self.lower_expression(&args[0]);
                let prefix = self.lower_expression(&suffix_args[0]);
                let number = self.lower_expression(&suffix_args[1]);
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::Global("rt_string_append_literal_i64_owned".to_string()),
                        vec![value, prefix, number],
                        MirType { data_type: DataType::Str },
                    ),
                    loc,
                );
                let resolved_name = self.resolve_call_name(name);
                let params = self.callee_params(&resolved_name);
                self.mark_moved_call_args(&params, args, 0);
                MirValue::temp(result)
            }
            Expression::Call {
                name,
                args,
                data_type,
                ..
            } if name == "own::" => {
                if let DataType::DynTrait { trait_name, .. } = data_type {
                    return self.lower_dyn_object(args.first(), trait_name, loc);
                }
                let payload = match data_type {
                    DataType::Box { inner } if **inner != DataType::Unknown => (**inner).clone(),
                    DataType::DynTrait { .. } => args
                        .first()
                        .map(extract_data_type)
                        .unwrap_or(DataType::Unknown),
                    _ => args
                        .first()
                        .map(extract_data_type)
                        .unwrap_or(DataType::Unknown),
                };
                self.lower_box_value(args.first(), &payload, loc)
            }
            Expression::Call {
                name,
                args,
                data_type,
                ..
            } if name == "__if_expr" && args.len() == 3 => {
                let cond = self.lower_expression(&args[0]);
                let then_expr = Self::extract_closure_expr(&args[1]);
                let else_expr = Self::extract_closure_expr(&args[2]);
                let then_val = self.lower_expression(then_expr);
                let else_val = self.lower_expression(else_expr);
                let result = self.new_temp();
                let ret_ty = MirType {
                    data_type: data_type.clone(),
                };

                let pre_ifexpr = self.current_block;
                self.func.blocks[pre_ifexpr].push(Some(result), MirOp::Alloca(ret_ty.clone()), loc);

                let then_block = self.new_block("ifexpr_then");
                let else_block = self.new_block("ifexpr_else");
                let end_block = self.new_block("ifexpr_end");

                self.func.blocks[pre_ifexpr].terminator =
                    MirTerminator::BrCond(cond, then_block, else_block);

                self.func.blocks[then_block].push(
                    None,
                    MirOp::Store(MirValue::temp(result), then_val),
                    loc,
                );
                self.func.blocks[then_block].terminator = MirTerminator::Br(end_block);

                self.func.blocks[else_block].push(
                    None,
                    MirOp::Store(MirValue::temp(result), else_val),
                    loc,
                );
                self.func.blocks[else_block].terminator = MirTerminator::Br(end_block);

                let loaded = self.new_temp();
                self.func.blocks[end_block].push(
                    Some(loaded),
                    MirOp::Load(MirValue::temp(result), ret_ty),
                    loc,
                );
                self.current_block = end_block;
                MirValue::temp(loaded)
            }
            Expression::Call { name, args, .. } if name == "__type_matches" => {
                MirValue::Const(MirConst::Bool(true))
            }
            // bits::<T>(value) — bit-level reinterpretation between same-width
            // scalars. typeck has already validated the widths, so this lowers
            // straight to MirOp::BitCast (no runtime call, no builtin).
            Expression::Call { name, args, .. } if crate::bitcast_target(name).is_some() => {
                let target = crate::bitcast_target(name).unwrap_or(DataType::Unknown);
                let source = self.lower_expression(&args[0]);
                let dst_type = MirType { data_type: target };
                let result = self.new_temp();
                let block = self.current_block;
                self.func.blocks[block].push(Some(result), MirOp::BitCast(source, dst_type), loc);
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "range" => {
                let mir_args: Vec<MirValue> =
                    args.iter().map(|a| self.lower_expression(a)).collect();
                let result = self.new_temp();
                let last = self.current_block;
                let callee = match mir_args.len() {
                    3 => "rt_math_range_step_i64",
                    2 => "rt_math_range_between_i64",
                    _ => "rt_math_range_i64",
                };
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::Global(callee.to_string()),
                        mir_args,
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "len" && !args.is_empty() => {
                let arg_val = self.lower_expression(&args[0]);
                let arg_type = extract_data_type(&args[0]);
                // Constant folding: if len() is called on a string literal, emit the length directly.
                if let MirValue::Const(MirConst::Str(s)) = &arg_val
                    && matches!(
                        arg_type,
                        DataType::Str | DataType::Ref { .. } | DataType::RefMut { .. }
                    )
                {
                    let len = s.len() as i64;
                    let result = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(result),
                        MirOp::Copy(MirValue::Const(MirConst::Int(len))),
                        loc,
                    );
                    return MirValue::temp(result);
                }
                let rt_name = match arg_type {
                    DataType::Str | DataType::Ref { .. } | DataType::RefMut { .. } => {
                        "rt_strings_len"
                    }
                    DataType::Vector { .. } | DataType::List => "rt_list_len",
                    DataType::Map { .. } | DataType::Dict => "rt_dicts_len",
                    _ => "rt_list_len",
                };
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::Global(rt_name.to_string()),
                        vec![arg_val],
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "contains" && args.len() == 2 => {
                let haystack_val = self.lower_expression(&args[0]);
                let needle_val = self.lower_expression(&args[1]);
                let arg_type = extract_data_type(&args[0]);
                let rt_name = match &arg_type {
                    DataType::Str | DataType::Ref { .. } | DataType::RefMut { .. } => {
                        "rt_strings_contains"
                    }
                    DataType::Vector { element_type, .. }
                        if matches!(
                            &**element_type,
                            DataType::I64
                                | DataType::I128
                                | DataType::U128
                                | DataType::Unknown
                                | DataType::Anything
                        ) =>
                    {
                        "rt_lists_contains_i64"
                    }
                    DataType::List => "rt_lists_contains_i64",
                    _ => "rt_lists_contains_i64",
                };
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::Global(rt_name.to_string()),
                        vec![haystack_val, needle_val],
                        MirType {
                            data_type: DataType::Bool,
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "lists.map" && args.len() == 2 => {
                self.lower_lists_map(args)
            }
            Expression::Call { name, args, .. } if name == "lists.filter" && args.len() == 2 => {
                self.lower_lists_filter(args)
            }
            Expression::Call { name, args, .. } if name == "lists.fold" && args.len() == 3 => {
                self.lower_lists_fold(args)
            }
            // Pointer intrinsics: lowered directly to LLVM GEP/Load/Store
            // instead of runtime calls.
            // Byte-granular pointer arithmetic. The GEP element type must be
            // `i8` so that one index step advances exactly one byte; using `ptr`
            // would stride by the pointer size and silently address the wrong
            // element. The dedicated codegen form also preserves the runtime
            // helper's null-in/null-out behavior without a C call. The explicit
            // `rt_ptr_add_nonnull` form is for callers that guarantee a valid,
            // non-null base and want to avoid the repeated null-preserving select.
            Expression::Call { name, args, .. }
                if matches!(name.as_str(), "rt_ptr_add" | "rt_ptr_add_nonnull")
                    && args.len() == 2 =>
            {
                let mut base = self.lower_expression(&args[0]);
                if !matches!(extract_data_type(&args[0]), DataType::Pointer(_)) {
                    let converted = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(converted),
                        MirOp::IntToPtr(
                            base,
                            MirType {
                                data_type: DataType::Pointer(Box::new(DataType::Unknown)),
                            },
                        ),
                        loc,
                    );
                    base = MirValue::temp(converted);
                }
                let delta = self.lower_expression(&args[1]);
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Gep(base, vec![delta], name.clone()),
                    loc,
                );
                MirValue::temp(result)
            }
            // Load a u32 and widen it to the i64 the builtin is declared to
            // return, so callers never see a truncated value.
            Expression::Call { name, args, .. } if name == "rt_read_u32" && args.len() == 1 => {
                let p = self.lower_expression(&args[0]);
                let loaded = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(loaded),
                    MirOp::Load(
                        p,
                        MirType {
                            data_type: DataType::I32,
                        },
                    ),
                    loc,
                );
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::ZExt(
                        MirValue::temp(loaded),
                        MirType {
                            data_type: DataType::I64,
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            // Truncate the i64 value to u32 before storing so an 8-byte store
            // never spills into the neighbouring element.
            Expression::Call { name, args, .. } if name == "rt_write_u32" && args.len() == 2 => {
                let p = self.lower_expression(&args[0]);
                let v = self.lower_expression(&args[1]);
                let narrowed = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(narrowed),
                    MirOp::Trunc(
                        v,
                        MirType {
                            data_type: DataType::I32,
                        },
                    ),
                    loc,
                );
                let last = self.current_block;
                self.func.blocks[last].push(None, MirOp::Store(p, MirValue::temp(narrowed)), loc);
                MirValue::Const(MirConst::None)
            }
            Expression::Call {
                name,
                args,
                data_type,
                ..
            } => {
                // `super.method()` reaches the method of the parent: the
                // parent of the type, or the method of the parent skill that
                // the implementation of the child has to answer too.
                if let Some((prefix, method)) = name.split_once('.')
                    && prefix == "super"
                    && !name.contains("::")
                    && let Some(symbol) = self.resolve_super_method_symbol(method)
                {
                    let receiver = self.lower_expression(&Expression::Identifier(
                        crate::parser::ast::Identifier {
                            name: "self".to_string(),
                            data_type: DataType::Unknown,
                            line: 0,
                            column: 0,
                        },
                    ));
                    let mut instance_args = vec![receiver];
                    instance_args.extend(self.lower_call_args(name, args));
                    // The receiver is the first parameter of the method, and
                    // the arguments are the ones after it.
                    let params = self.callee_params(&symbol);
                    self.mark_moved_call_args(&params, args, 1);
                    let callee = MirValue::FunctionRef {
                        name: symbol,
                        env: Box::new(MirValue::Const(MirConst::None)),
                    };
                    return self.emit_call_op(callee, instance_args, data_type, loc);
                }
                let is_instance_method = name.contains('.')
                    && !name.contains("::")
                    && name
                        .split_once('.')
                        .map(|(prefix, _method)| self.var_types.contains_key(prefix))
                        .unwrap_or(false);
                let (mut resolved_name, mir_args) = if is_instance_method {
                    let (prefix, method) = name.split_once('.').unwrap();
                    let var_ty = self.var_types.get(prefix).unwrap().clone();
                    // A trait object dispatches dynamically: the method comes
                    // from the skill, and the vtable of the object decides the
                    // implementation that runs.
                    if let DataType::DynTrait { trait_name, .. } = &var_ty {
                        return self.lower_dyn_call(
                            prefix,
                            method,
                            trait_name,
                            args,
                            data_type,
                            loc,
                        );
                    }
                    let struct_name = match &var_ty {
                        DataType::StructNamed(s) | DataType::EnumNamed(s) => s.clone(),
                        _ => String::new(),
                    };
                    let norm = struct_name
                        .split_once('[')
                        .map(|(b, _)| b.to_string())
                        .unwrap_or(struct_name);
                    // A type that extends another inherits the methods of the
                    // parent: the method the child does not replace is the
                    // one of the parent.
                    let qualified = self.resolve_method_symbol(&norm, method);
                    match qualified {
                        Some(qn) => {
                            let receiver = self.lower_expression(&Expression::Identifier(
                                crate::parser::ast::Identifier {
                                    name: prefix.to_string(),
                                    data_type: DataType::Unknown,
                                    line: 0,
                                    column: 0,
                                },
                            ));
                            let mut instance_args = vec![receiver];
                            instance_args.extend(self.lower_call_args(name, args));
                            (qn, instance_args)
                        }
                        None => {
                            let mir_args = self.lower_call_args(name, args);
                            let resolved = self.resolve_call_name(name);
                            (resolved, mir_args)
                        }
                    }
                } else {
                    let resolved = self.resolve_call_name(name);
                    // The arguments of a function of C may carry a callback,
                    // and a callback crosses the boundary as a trampoline.
                    let extern_params: Vec<DataType> = self
                        .extern_signatures
                        .get(&resolved)
                        .cloned()
                        .unwrap_or_default();
                    let mir_args = self.lower_call_args_to(name, args, &extern_params);
                    (resolved, mir_args)
                };
                // A value of a type with a single owner is moved into the call
                // when the parameter takes it by value: the callee owns it
                // from then on, and the caller must not release it again.
                let callee_params = self.callee_params(&resolved_name);
                if let Some((receiver_name, _method)) = name.split_once('.')
                    && is_instance_method
                    && let Some(param_ty) = callee_params.first()
                    && super::stmt::is_unique_owner_type(param_ty)
                {
                    let receiver_ty = self
                        .var_types
                        .get(receiver_name)
                        .cloned()
                        .unwrap_or(DataType::Unknown);
                    self.mark_moved_binding(receiver_name, &receiver_ty);
                }
                self.mark_moved_call_args(&callee_params, args, if is_instance_method { 1 } else { 0 });
                // A constructor keeps the values it is given: the aggregate it
                // allocates holds the pointers it was handed. The local that
                // holds one of them must not release it, or the aggregate
                // would point at freed storage.
                self.mark_constructor_arguments_escaped(&resolved_name, &data_type, args);

                // A construction of a generic struct (`Box[i64](42)`) calls the
                // constructor of that instantiation, not the erased declaration.
                // The typechecker already put the instantiated name in
                // `data_type`; the call name is still the declaration's.
                if !is_instance_method
                    && let DataType::StructNamed(struct_name) = data_type
                    && struct_name.contains('[')
                {
                    let (struct_base, _) = crate::types::generics::split_nominal(struct_name);
                    let (call_base, _) = crate::types::generics::split_nominal(name);
                    let canonical =
                        crate::types::generics::canonical_instantiation_name(struct_name);
                    if struct_base == call_base && self.struct_types.contains_key(&canonical) {
                        resolved_name =
                            crate::types::generics::sanitize_aggregate_symbol(&canonical);
                    }
                }

                // Handle Maybe[T] builtin methods as inline struct operations
                if matches!(
                    resolved_name.as_str(),
                    "maybe.is.some"
                        | "maybe.is.none"
                        | "maybe.unwrap.i64"
                        | "maybe.unwrap.str"
                        | "maybe.unwrap.f64"
                        | "maybe.unwrap.ptr"
                        | "maybe.unwrap.or.i64"
                        | "maybe.unwrap.or.str"
                        | "maybe.unwrap.or.f64"
                        | "maybe.unwrap.or.ptr"
                ) {
                    // The inline form belongs to the language-level `maybe[T]`
                    // value. The standard library carries a `maybe` handle under
                    // the same names, and a handle is a pointer, so the
                    // receiver's own type decides which one the call means.
                    let receiver_is_maybe = args
                        .first()
                        .map(|receiver| {
                            matches!(extract_data_type(receiver), DataType::Maybe { .. })
                        })
                        .unwrap_or(false);
                    if receiver_is_maybe {
                        return self.lower_maybe_builtin(&resolved_name, mir_args, data_type, loc);
                    }
                }

                let is_closure_var = self
                    .var_types
                    .get(name)
                    .map(|ty| matches!(ty, DataType::Closure { .. } | DataType::Function))
                    .unwrap_or(false);

                let callee = if is_closure_var {
                    if let Some(&ptr) = self.vars.get(name) {
                        MirValue::Temp(ptr)
                    } else {
                        MirValue::FunctionRef {
                            name: resolved_name,
                            env: Box::new(MirValue::Const(MirConst::None)),
                        }
                    }
                } else {
                    MirValue::FunctionRef {
                        name: resolved_name,
                        env: Box::new(MirValue::Const(MirConst::None)),
                    }
                };

                self.emit_call_op(callee, mir_args, data_type, loc)
            }
            Expression::UseMacro { inner } => self.lower_expression(inner),
            Expression::MacroCall { inner } => self.lower_expression(inner),
            Expression::Catch { body, .. } => self.lower_catch_expression(body, loc),
            Expression::Closure {
                params,
                body,
                return_type,
                capture,
                capture_modes,
            } => self.lower_capturing_closure(params, body, return_type, capture, capture_modes),
            Expression::Match {
                value,
                cases,
                default,
                data_type,
                ..
            } => {
                let value_type = extract_data_type(value);
                let match_val = self.lower_expression(value);
                let result_ptr = self.new_temp();
                let result_type = MirType {
                    data_type: data_type.clone(),
                };
                let initial_block = self.current_block;

                self.func.blocks[initial_block].push(
                    Some(result_ptr),
                    MirOp::Alloca(result_type.clone()),
                    loc,
                );

                let n = cases.len();

                // Allocate every block up front so that case bodies (which may
                // create their own blocks via if/while/for/nested match) never
                // shift the fixed block indices the chk chain points at.
                let mut chk_blocks = Vec::with_capacity(n);
                for i in 0..n {
                    chk_blocks.push(self.new_block(&format!("match_chk_{}", i)));
                }
                let mut case_blocks = Vec::with_capacity(n);
                for i in 0..n {
                    case_blocks.push(self.new_block(&format!("match_case_{}", i)));
                }
                // A guarded arm needs a block of its own for the body: the
                // guard runs in the block of the arm and decides whether the
                // body is entered at all.
                let mut body_blocks: Vec<Option<usize>> = Vec::with_capacity(n);
                for (i, (pattern, _)) in cases.iter().enumerate() {
                    if super::pattern::match_arm_guard(pattern).is_some() {
                        body_blocks.push(Some(self.new_block(&format!("match_body_{}", i))));
                    } else {
                        body_blocks.push(None);
                    }
                }
                let default_idx = self.new_block("match_default");
                let end_idx = self.new_block("match_end");

                self.func.blocks[initial_block].terminator =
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
                for (i, (pattern, body)) in cases.iter().enumerate() {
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
                        let body_block =
                            body_blocks[i].expect("a guarded arm always has a body block");
                        self.func.blocks[cs].terminator =
                            MirTerminator::BrCond(guard_value, body_block, next);
                        self.current_block = body_block;
                    }
                    let body_val = self.lower_expression(body);
                    self.func.blocks[self.current_block].push(
                        None,
                        MirOp::Store(MirValue::temp(result_ptr), body_val),
                        loc,
                    );
                    self.func.blocks[self.current_block].terminator = MirTerminator::Br(end_idx);
                }

                self.current_block = default_idx;
                {
                    let default_val = self.lower_expression(default);
                    self.func.blocks[self.current_block].push(
                        None,
                        MirOp::Store(MirValue::temp(result_ptr), default_val),
                        loc,
                    );
                    self.func.blocks[self.current_block].terminator = MirTerminator::Br(end_idx);
                }

                self.current_block = end_idx;
                let loaded = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(loaded),
                    MirOp::Load(MirValue::temp(result_ptr), result_type),
                    loc,
                );
                MirValue::temp(loaded)
            }
            Expression::NamedArg { value, .. } => self.lower_expression(value),
            Expression::MemberAccess {
                target,
                member,
                data_type,
            } => {
                if let DataType::Tuple { .. } = extract_data_type(target) {
                    let index: usize = member.parse().unwrap_or(0);
                    let target_val = self.lower_expression(target);
                    let result = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(result),
                        MirOp::ExtractValue(
                            target_val.clone(),
                            target_val,
                            vec![index],
                        ),
                        loc,
                    );
                    return MirValue::temp(result);
                }
                let struct_name = self.get_struct_name(target);
                if let Some(struct_name) = struct_name {
                    // Prefer the instantiated layout (`Box[str]`) over the
                    // declaration (`Box`): only the former knows what `T`
                    // became.
                    let canonical_name =
                        crate::types::generics::canonical_instantiation_name(&struct_name);
                    let layout_name = if self.struct_types.contains_key(&canonical_name) {
                        canonical_name
                    } else {
                        struct_name
                            .split_once('[')
                            .map(|(base, _)| base.to_string())
                            .unwrap_or(struct_name)
                    };
                    if let Some(fields) = self.struct_types.get(&layout_name)
                        && let Some(field_index) =
                            fields.iter().position(|(name, _)| name == member)
                    {
                        let actual_field_type = fields[field_index].1.clone();
                        let target_val = self.lower_expression(target);
                        let last = self.current_block;
                        let gep_result = self.new_temp();
                        self.func.blocks[last].push(
                            Some(gep_result),
                            MirOp::Gep(
                                target_val,
                                vec![
                                    MirValue::Const(MirConst::Int(0)),
                                    MirValue::Const(MirConst::Int(field_index as i64)),
                                ],
                                layout_name.clone(),
                            ),
                            loc,
                        );
                        if matches!(
                            actual_field_type,
                            DataType::Array { .. } | DataType::StructNamed(_)
                        ) {
                            return MirValue::temp(gep_result);
                        }
                        let load_result = self.new_temp();
                        self.func.blocks[last].push(
                            Some(load_result),
                            MirOp::Load(
                                MirValue::temp(gep_result),
                                MirType {
                                    data_type: actual_field_type.clone(),
                                },
                            ),
                            loc,
                        );
                        if *data_type != actual_field_type {
                            return self.emit_convert(
                                MirValue::temp(load_result),
                                &actual_field_type,
                                data_type,
                                loc,
                            );
                        }
                        return MirValue::temp(load_result);
                    }
                }
                MirValue::Const(MirConst::None)
            }
            Expression::Tuple {
                elements,
                data_type,
            } => match data_type {
                DataType::Tuple { elements: field_types } => {
                    // A tuple is a literal aggregate. Build it in a slot: each
                    // element is stored at its position, and the whole value is
                    // loaded back so a tuple behaves like any other value.
                    let tuple_llvm = llvm_type_str(data_type);
                    let slot = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(slot),
                        MirOp::Alloca(MirType {
                            data_type: data_type.clone(),
                        }),
                        loc,
                    );
                    for (i, e) in elements.iter().enumerate() {
                        let mut value = self.lower_expression(e);
                        let declared = field_types.get(i).cloned().unwrap_or(DataType::Unknown);
                        let actual = extract_data_type(e);
                        if needs_convert(&actual, &declared) {
                            value = self.emit_convert(value, &actual, &declared, loc);
                        }
                        let last = self.current_block;
                        let gep = self.new_temp();
                        self.func.blocks[last].push(
                            Some(gep),
                            MirOp::Gep(
                                MirValue::temp(slot),
                                vec![
                                    MirValue::Const(MirConst::Int(0)),
                                    MirValue::Const(MirConst::Int(i as i64)),
                                ],
                                tuple_llvm.clone(),
                            ),
                            loc,
                        );
                        self.func.blocks[last].push(
                            None,
                            MirOp::Store(MirValue::temp(gep), value),
                            loc,
                        );
                    }
                    let loaded = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(loaded),
                        MirOp::Load(MirValue::temp(slot), MirType {
                            data_type: data_type.clone(),
                        }),
                        loc,
                    );
                    MirValue::temp(loaded)
                }
                DataType::StructNamed(name) => {
                    let canonical_name = crate::types::generics::canonical_instantiation_name(name);
                    let layout_name = if self.struct_types.contains_key(&canonical_name) {
                        canonical_name.clone()
                    } else {
                        name.split_once('[')
                            .map(|(base, _)| base.to_string())
                            .unwrap_or_else(|| name.clone())
                    };
                    let constructor = crate::types::generics::sanitize_aggregate_symbol(&canonical_name);
                    // The aggregate keeps the pointers it is given, and the
                    // local that holds one of them must not release it at the
                    // end of the scope: the aggregate would point at storage
                    // the allocator had already given back.
                    //
                    // A literal is a constructor call in every other way, and
                    // it has to keep the values it is given as well.
                    self.mark_constructor_arguments_escaped(&constructor, data_type, elements);
                    let field_types: Vec<DataType> = self
                        .struct_types
                        .get(&layout_name)
                        .map(|fields| fields.iter().map(|(_, t)| t.clone()).collect())
                        .unwrap_or_default();
                    let mir_args: Vec<MirValue> = elements
                        .iter()
                        .enumerate()
                        .map(|(i, e)| {
                            let lowered = self.lower_expression(e);
                            let ft = field_types.get(i).cloned().unwrap_or(DataType::Unknown);
                            self.materialize_array_value(
                                lowered,
                                &ft,
                                expression_location(e).to_tuple(),
                            )
                        })
                        .collect();
                    let result = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(result),
                        MirOp::Call(
                            MirValue::FunctionRef {
                                name: constructor,
                                env: Box::new(MirValue::Const(MirConst::None)),
                            },
                            mir_args,
                            MirType {
                                data_type: data_type.clone(),
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(result)
                }
                _ => {
                    debug_assert!(false, "unhandled Expression variant in lowering");
                    MirValue::Const(MirConst::None)
                }
            },

            Expression::Index {
                target,
                index,
                data_type,
            } => {
                if let Some(value) = lower_index_read(self, target, index, data_type) {
                    return value;
                }
                let target_val = self.lower_expression(target);
                let index_val = self.lower_expression(index);
                // Indexing auto-derefs a reference to a collection, so a
                // `v :&vec[T]` parameter uses the same direct load/store path
                // as an owned `vec[T]` binding instead of an extern call per
                // element.
                let target_type = match extract_data_type(target) {
                    DataType::Ref { inner } | DataType::RefMut { inner } => *inner,
                    other => other,
                };
                let last = self.current_block;

                // Determine the upper bound (array size constant or vec len)
                let upper_bound = match &target_type {
                    DataType::Array { size, .. } => MirValue::Const(MirConst::Int(*size as i64)),
                    DataType::Vector { .. } | DataType::List => {
                        self.emit_collection_len(target_val.clone(), loc)
                    }
                    _ => {
                        // Non-indexable type; skip bounds check (code already type-checked)
                        MirValue::Const(MirConst::Int(0))
                    }
                };

                let need_check = matches!(
                    &target_type,
                    DataType::Array { .. } | DataType::Vector { .. } | DataType::List
                );

                if need_check {
                    let cont_block = self.emit_bounds_check(index_val.clone(), upper_bound, loc);

                    // OK block: GEP + Load (the actual memory access)
                    let ok_block = self.current_block;
                    let gep = self.new_temp();
                    let elem_llvm = llvm_elem_type_str(data_type);
                    let adjusted_index =
                        if matches!(target_type, DataType::Vector { .. } | DataType::List) {
                            let elem_size = llvm_type_byte_size(&elem_llvm);
                            let header_offset = 8 / elem_size;
                            let adj = self.new_temp();
                            self.func.blocks[ok_block].push(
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
                    self.func.blocks[ok_block].push(
                        Some(gep),
                        MirOp::Gep(target_val, vec![adjusted_index], elem_llvm),
                        loc,
                    );
                    let loaded = self.new_temp();
                    self.func.blocks[ok_block].push(
                        Some(loaded),
                        MirOp::Load(
                            MirValue::temp(gep),
                            MirType {
                                data_type: data_type.clone(),
                            },
                        ),
                        loc,
                    );
                    self.func.blocks[ok_block].terminator = MirTerminator::Br(cont_block);

                    self.current_block = cont_block;
                    MirValue::temp(loaded)
                } else {
                    let gep = self.new_temp();
                    let elem_llvm = llvm_elem_type_str(data_type);
                    self.func.blocks[last].push(
                        Some(gep),
                        MirOp::Gep(target_val, vec![index_val], elem_llvm),
                        loc,
                    );
                    let loaded = self.new_temp();
                    self.func.blocks[last].push(
                        Some(loaded),
                        MirOp::Load(
                            MirValue::temp(gep),
                            MirType {
                                data_type: data_type.clone(),
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(loaded)
                }
            }
            Expression::Reference { expr, .. } => {
                if let Expression::Identifier(id) = expr.as_ref() {
                    if let Some(&ptr) = self.vars.get(&id.name) {
                        // `&str` uses the same pointer ABI as `str`: borrowing
                        // a string binding must yield its character pointer,
                        // not the address of the local slot that stores it.
                        if self.var_types.get(&id.name) == Some(&DataType::Str) {
                            let loaded = self.new_temp();
                            let block = self.current_block;
                            self.func.blocks[block].push(
                                Some(loaded),
                                MirOp::Load(
                                    MirValue::temp(ptr),
                                    MirType {
                                        data_type: DataType::Str,
                                    },
                                ),
                                loc,
                            );
                            return MirValue::temp(loaded);
                        }
                        MirValue::temp(ptr)
                    } else {
                        MirValue::Const(MirConst::None)
                    }
                } else {
                    MirValue::Const(MirConst::None)
                }
            }
            Expression::Dereference { expr, data_type } => {
                let ptr_val = self.lower_expression(expr);
                let source_type = extract_data_type(expr);
                if is_trivial_deref(&source_type, data_type) {
                    ptr_val
                } else {
                    let loaded = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(loaded),
                        MirOp::Load(
                            ptr_val,
                            MirType {
                                data_type: data_type.clone(),
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(loaded)
                }
            }
            Expression::UnaryOp {
                operator, operand, ..
            } => {
                let op_val = self.lower_expression(operand);
                let result = self.new_temp();
                let last = self.current_block;
                match operator.as_str() {
                    "-" => {
                        let zero = MirValue::Const(MirConst::Int(0));
                        self.func.blocks[last].push(Some(result), MirOp::Sub(zero, op_val), loc);
                    }
                    "!" => {
                        let zero = MirValue::Const(MirConst::Bool(false));
                        self.func.blocks[last].push(
                            Some(result),
                            MirOp::ICmp(MirCmp::Eq, op_val, zero),
                            loc,
                        );
                    }
                    _ => {}
                }
                MirValue::temp(result)
            }
            Expression::List {
                elements,
                element_type: _,
                data_type,
            } => match data_type {
                DataType::Array { element_type, .. } => {
                    let last = self.current_block;
                    let arr_ptr = self.new_temp();
                    self.func.blocks[last].push(
                        Some(arr_ptr),
                        MirOp::Alloca(MirType {
                            data_type: data_type.clone(),
                        }),
                        loc,
                    );
                    let elem_llvm = llvm_elem_type_str(element_type);
                    for (i, elem) in elements.iter().enumerate() {
                        let elem_val = self.lower_expression(elem);
                        let last = self.current_block;
                        let gep = self.new_temp();
                        self.func.blocks[last].push(
                            Some(gep),
                            MirOp::Gep(
                                MirValue::temp(arr_ptr),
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
                    MirValue::temp(arr_ptr)
                }
                DataType::Vector { element_type, .. } => {
                    let last = self.current_block;
                    let list_ptr = self.new_temp();
                    self.func.blocks[last].push(
                        Some(list_ptr),
                        MirOp::Alloca(MirType {
                            data_type: DataType::Unknown,
                        }),
                        loc,
                    );
                    let init = self.new_temp();
                    // Boolean vectors store 1 byte per element (bool is i1);
                    // every other element type keeps the 8-byte slot layout
                    // (i64/char via push_i64, pointers via push_ptr).
                    let elem_size = if matches!(element_type.as_ref(), DataType::Bool) {
                        1
                    } else {
                        8
                    };
                    self.func.blocks[last].push(
                        Some(init),
                        MirOp::Call(
                            MirValue::Global("rt_list_create".to_string()),
                            vec![
                                MirValue::Const(MirConst::Int(4)),
                                MirValue::Const(MirConst::Int(elem_size)),
                            ],
                            MirType {
                                data_type: DataType::Unknown,
                            },
                        ),
                        loc,
                    );
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        None,
                        MirOp::Store(MirValue::temp(list_ptr), MirValue::temp(init)),
                        loc,
                    );
                    let push_fn = match element_type.as_ref() {
                        DataType::I64 | DataType::U64 | DataType::Char => "rt_list_push_i64",
                        // An f64 occupies the same 8-byte slot as an i64, but the
                        // slot holds a raw 64-bit pattern, so the element is
                        // bitcast before the push. This used to fall through to
                        // push_ptr, which stored the double as a pointer: a
                        // literal like [1.0 2.0] :vec[f64] compiled cleanly and
                        // then read back as all zeros, with the correct length,
                        // so nothing about the program said it was broken.
                        // f32 vectors are still unsupported and keep the
                        // catch-all: a 4-byte element has no 8-byte slot push,
                        // and fixing that needs a matching read path.
                        DataType::F64 => "rt_list_push_i64",
                        DataType::Bool => "rt_list_push_scalar",
                        _ => "rt_list_push_ptr",
                    };
                    for elem in elements {
                        let elem_val = self.lower_expression(elem);
                        let elem_val = if matches!(element_type.as_ref(), DataType::F64) {
                            let bits = self.new_temp();
                            let last = self.current_block;
                            self.func.blocks[last].push(
                                Some(bits),
                                MirOp::BitCast(
                                    elem_val,
                                    MirType {
                                        data_type: DataType::I64,
                                    },
                                ),
                                loc,
                            );
                            MirValue::temp(bits)
                        } else {
                            elem_val
                        };
                        let last = self.current_block;
                        let loaded = self.new_temp();
                        self.func.blocks[last].push(
                            Some(loaded),
                            MirOp::Load(
                                MirValue::temp(list_ptr),
                                MirType {
                                    data_type: DataType::Unknown,
                                },
                            ),
                            loc,
                        );
                        let pushed = self.new_temp();
                        let mut push_args = vec![MirValue::temp(loaded), elem_val];
                        if push_fn == "rt_list_push_scalar" {
                            push_args.push(MirValue::Const(MirConst::Int(elem_size)));
                        }
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            Some(pushed),
                            MirOp::Call(
                                MirValue::Global(push_fn.to_string()),
                                push_args,
                                MirType {
                                    data_type: DataType::Unknown,
                                },
                            ),
                            loc,
                        );
                        let last = self.current_block;
                        self.func.blocks[last].push(
                            None,
                            MirOp::Store(MirValue::temp(list_ptr), MirValue::temp(pushed)),
                            loc,
                        );
                    }
                    let last = self.current_block;
                    let final_list = self.new_temp();
                    self.func.blocks[last].push(
                        Some(final_list),
                        MirOp::Load(
                            MirValue::temp(list_ptr),
                            MirType {
                                data_type: DataType::Unknown,
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(final_list)
                }
                _ => {
                    debug_assert!(false, "unhandled Expression variant in lowering");
                    MirValue::Const(MirConst::None)
                }
            },
            Expression::EnumVariantPath {
                enum_name,
                variant_name,
                data_type,
                ..
            } => {
                let variant_full = format!(
                    "{}.{}",
                    crate::types::generics::canonical_instantiation_name(enum_name),
                    variant_name
                );
                let variant_symbol =
                    crate::types::generics::sanitize_aggregate_symbol(&variant_full);
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::FunctionRef {
                            name: variant_symbol,
                            env: Box::new(MirValue::Const(MirConst::None)),
                        },
                        Vec::new(),
                        MirType {
                            data_type: data_type.clone(),
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                data_type,
                ..
            } => {
                // The tagged aggregate holds the pointers it is given, so the
                // local that holds one of them must not release it.
                self.mark_enum_payloads_escaped(enum_name, variant_name, payloads);
                let variant_full = format!(
                    "{}.{}",
                    crate::types::generics::canonical_instantiation_name(enum_name),
                    variant_name
                );
                let payload_types: Vec<DataType> = self
                    .enum_payloads
                    .get(&variant_full)
                    .map(|fields| fields.iter().map(|(_, t)| t.clone()).collect())
                    .unwrap_or_default();
                let mir_args: Vec<MirValue> = payloads
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let lowered = self.lower_expression(p);
                        let pt = payload_types.get(i).cloned().unwrap_or(DataType::Unknown);
                        self.materialize_array_value(
                            lowered,
                            &pt,
                            expression_location(p).to_tuple(),
                        )
                    })
                    .collect();
                let variant_symbol =
                    crate::types::generics::sanitize_aggregate_symbol(&variant_full);
                let result = self.new_temp();
                let last = self.current_block;
                self.func.blocks[last].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::FunctionRef {
                            name: variant_symbol,
                            env: Box::new(MirValue::Const(MirConst::None)),
                        },
                        mir_args,
                        MirType {
                            data_type: data_type.clone(),
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Dict {
                entries, data_type, ..
            } => {
                let vt = match data_type {
                    DataType::Map { value_type, .. } => value_type.as_ref(),
                    _ => &DataType::Unknown,
                };
                let last = self.current_block;
                let dict_ptr = self.new_temp();
                self.func.blocks[last].push(
                    Some(dict_ptr),
                    MirOp::Alloca(MirType {
                        data_type: DataType::Unknown,
                    }),
                    loc,
                );
                let last = self.current_block;
                self.func.blocks[last].push(
                    None,
                    MirOp::Store(MirValue::temp(dict_ptr), MirValue::Const(MirConst::None)),
                    loc,
                );
                for (key_expr, val_expr) in entries {
                    let key_val = self.lower_expression(key_expr);
                    let val_val = self.lower_expression(val_expr);
                    let last = self.current_block;
                    let cur_dict = self.new_temp();
                    self.func.blocks[last].push(
                        Some(cur_dict),
                        MirOp::Load(
                            MirValue::temp(dict_ptr),
                            MirType {
                                data_type: DataType::Unknown,
                            },
                        ),
                        loc,
                    );
                    let is_scalar = vt == &DataType::I64
                        || vt == &DataType::I128
                        || vt == &DataType::U64
                        || vt == &DataType::U128
                        || vt == &DataType::Char
                        || vt == &DataType::Bool
                        || vt == &DataType::I32
                        || vt == &DataType::U32;
                    let is_bool = vt == &DataType::Bool;
                    let set_fn = if is_bool {
                        "rt_dict_set_i64"
                    } else if is_scalar {
                        "rt_dicts_set_i64"
                    } else {
                        "rt_dicts_set_with_kind"
                    };
                    let mut call_args = vec![MirValue::temp(cur_dict), key_val.clone(), val_val];
                    if is_bool {
                        // Dict literal keys are always coerced to strings, so key
                        // kind is MIRE_KIND_STR (3) and key_i64 is 0. value_kind
                        // is MIRE_KIND_BOOL (2) → mire_kind_size = 1 → 1-byte slots.
                        call_args.insert(1, MirValue::Const(MirConst::Int(3)));
                        call_args.insert(2, MirValue::Const(MirConst::Int(data_type_to_kind(vt))));
                        call_args.insert(3, MirValue::Const(MirConst::Int(0)));
                    } else if !is_scalar {
                        call_args.push(MirValue::Const(MirConst::Int(data_type_to_kind(vt))));
                    }
                    let pushed = self.new_temp();
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        Some(pushed),
                        MirOp::Call(
                            MirValue::Global(set_fn.to_string()),
                            call_args,
                            MirType {
                                data_type: DataType::Unknown,
                            },
                        ),
                        loc,
                    );
                    let last = self.current_block;
                    self.func.blocks[last].push(
                        None,
                        MirOp::Store(MirValue::temp(dict_ptr), MirValue::temp(pushed)),
                        loc,
                    );
                }
                let last = self.current_block;
                let final_dict = self.new_temp();
                self.func.blocks[last].push(
                    Some(final_dict),
                    MirOp::Load(
                        MirValue::temp(dict_ptr),
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    ),
                    loc,
                );
                MirValue::temp(final_dict)
            }
            Expression::Some { value, data_type } => {
                // Unboxed Maybe: { i1 tag, T value }
                // tag = 1 for Some
                let lowered_value = self.lower_expression(value);
                let _inner_ty = match data_type {
                    DataType::Maybe { inner } => *inner.clone(),
                    _ => DataType::Unknown,
                };
                let struct_ty = MirType {
                    data_type: data_type.clone(),
                };
                // Allocate struct (zero-initialized = {i1 0, T zero})
                let ptr = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(ptr),
                    MirOp::Alloca(struct_ty.clone()),
                    loc,
                );
                // Load zero-initialized struct
                let base_struct = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(base_struct),
                    MirOp::Load(MirValue::temp(ptr), struct_ty.clone()),
                    loc,
                );
                // Insert tag = 1 at index 0. The tag is a one-bit field, so the
                // constant has to be a boolean: an integer constant lands an
                // `i64` in an `i1` slot and the module does not verify.
                let with_tag = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(with_tag),
                    MirOp::InsertValue(
                        MirValue::temp(base_struct),
                        MirValue::Const(MirConst::Bool(true)),
                        vec![0],
                    ),
                    loc,
                );
                // Insert value at index 1
                let with_value = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(with_value),
                    MirOp::InsertValue(MirValue::temp(with_tag), lowered_value, vec![1]),
                    loc,
                );
                MirValue::temp(with_value)
            }
            Expression::Ok { value, data_type } => {
                let lowered_value = self.lower_expression(value);
                let result_ptr = self.new_temp();
                let alloc_ty = MirType {
                    data_type: DataType::Unknown,
                };
                self.func.blocks[self.current_block].push(
                    Some(result_ptr),
                    MirOp::Alloca(alloc_ty.clone()),
                    loc,
                );
                let op = if data_type == &DataType::I64 {
                    MirOp::Call(
                        MirValue::Global("rt_result_ok_i64".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                } else if data_type == &DataType::Str {
                    MirOp::Call(
                        MirValue::Global("rt_result_ok_str".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                } else {
                    MirOp::Call(
                        MirValue::Global("rt_result_ok_ptr".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                };
                let lowered_op = self.new_temp();
                self.func.blocks[self.current_block].push(Some(lowered_op), op, loc);
                self.func.blocks[self.current_block].push(
                    None,
                    MirOp::Store(MirValue::temp(result_ptr), MirValue::temp(lowered_op)),
                    loc,
                );
                let restored = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(restored),
                    MirOp::Load(MirValue::temp(result_ptr), alloc_ty.clone()),
                    loc,
                );
                MirValue::temp(restored)
            }
            Expression::Err { value, data_type } => {
                let lowered_value = self.lower_expression(value);
                let result_ptr = self.new_temp();
                let alloc_ty = MirType {
                    data_type: DataType::Unknown,
                };
                self.func.blocks[self.current_block].push(
                    Some(result_ptr),
                    MirOp::Alloca(alloc_ty.clone()),
                    loc,
                );
                let op = if data_type == &DataType::I64 {
                    MirOp::Call(
                        MirValue::Global("rt_result_err_i64".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                } else if data_type == &DataType::Str {
                    MirOp::Call(
                        MirValue::Global("rt_result_err_str".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                } else {
                    MirOp::Call(
                        MirValue::Global("rt_result_err_ptr".to_string()),
                        vec![lowered_value],
                        MirType {
                            data_type: DataType::Unknown,
                        },
                    )
                };
                let lowered_op = self.new_temp();
                self.func.blocks[self.current_block].push(Some(lowered_op), op, loc);
                self.func.blocks[self.current_block].push(
                    None,
                    MirOp::Store(MirValue::temp(result_ptr), MirValue::temp(lowered_op)),
                    loc,
                );
                let restored = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(restored),
                    MirOp::Load(MirValue::temp(result_ptr), alloc_ty.clone()),
                    loc,
                );
                MirValue::temp(restored)
            }
            Expression::Try {
                expr,
                data_type: result_type,
            } => {
                let operand = self.lower_expression(expr);
                let container_type = extract_data_type(expr);
                let is_result = matches!(&container_type, DataType::Result { .. });
                let inner_type = result_type.clone();

                let file = MirValue::Const(MirConst::Str(self.filename.clone()));
                let line = MirValue::Const(MirConst::Int(loc.0 as i64));
                let col = MirValue::Const(MirConst::Int(loc.1 as i64));

                let unwrap_block = self.new_block("try_unwrap");
                let err_block = self.new_block("try_err");
                let pre_check = self.current_block;

                if is_result {
                    // Result: use existing runtime functions
                    let check_fn = "rt_result_is_err";
                    let check_raw = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(check_raw),
                        MirOp::Call(
                            MirValue::Global(check_fn.to_string()),
                            vec![operand.clone()],
                            MirType {
                                data_type: DataType::I64,
                            },
                        ),
                        loc,
                    );
                    let is_err = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(is_err),
                        MirOp::ICmp(
                            MirCmp::Ne,
                            MirValue::temp(check_raw),
                            MirValue::Const(MirConst::Int(0)),
                        ),
                        loc,
                    );
                    self.func.blocks[pre_check].terminator =
                        MirTerminator::BrCond(MirValue::temp(is_err), err_block, unwrap_block);
                    self.current_block = err_block;
                    self.func.blocks[err_block].terminator =
                        MirTerminator::Ret(Some(operand.clone()));
                    self.current_block = unwrap_block;
                    let unwrap_fn = match &inner_type {
                        DataType::I64 => "rt_result_unwrap_i64",
                        DataType::Str => "rt_result_unwrap_str",
                        DataType::F64 => "rt_result_unwrap_f64",
                        _ => "rt_result_unwrap_ptr",
                    };
                    let unwrapped = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(unwrapped),
                        MirOp::Call(
                            MirValue::Global(unwrap_fn.to_string()),
                            vec![operand.clone(), line, col, file],
                            MirType {
                                data_type: inner_type,
                            },
                        ),
                        loc,
                    );
                    MirValue::temp(unwrapped)
                } else {
                    // Maybe: unboxed struct { i1 tag, T value }
                    // Extract tag (index 0) and check if zero
                    let tag = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(tag),
                        MirOp::ExtractValue(operand.clone(), operand.clone(), vec![0]),
                        loc,
                    );
                    let is_none = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(is_none),
                        MirOp::ICmp(
                            MirCmp::Eq,
                            MirValue::temp(tag),
                            MirValue::Const(MirConst::Bool(false)),
                        ),
                        loc,
                    );
                    self.func.blocks[pre_check].terminator =
                        MirTerminator::BrCond(MirValue::temp(is_none), err_block, unwrap_block);
                    self.current_block = err_block;
                    self.func.blocks[err_block].terminator =
                        MirTerminator::Ret(Some(operand.clone()));
                    self.current_block = unwrap_block;
                    // Extract value (index 1)
                    let value = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(value),
                        MirOp::ExtractValue(operand.clone(), operand.clone(), vec![1]),
                        loc,
                    );
                    MirValue::temp(value)
                }
            }
            Expression::Pipeline {
                input,
                stage,
                safe,
                data_type,
                ..
            } => {
                // The safe pipeline (`value =>? stage`) runs the stage and
                // propagates the failure instead of unwrapping, exactly like the
                // `?` operator over a `maybe` or a `result`.
                if *safe {
                    // The stage hands back the container that carries the
                    // failure; the pipeline unwraps it afterwards.
                    let container = extract_data_type(stage);
                    let payload = match &container {
                        DataType::Maybe { inner } => *inner.clone(),
                        DataType::Result { ok, .. } => *ok.clone(),
                        _ => DataType::Unknown,
                    };
                    let safe_pipeline = Expression::Pipeline {
                        input: input.clone(),
                        stage: stage.clone(),
                        safe: false,
                        data_type: container,
                    };
                    return self.lower_expression(&Expression::Try {
                        expr: Box::new(safe_pipeline),
                        data_type: payload,
                    });
                }
                let input_val = self.lower_expression(input);
                // Function/identifier stage: call with input as first argument
                let stage_val = self.lower_expression(stage);
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::Call(
                        stage_val,
                        vec![input_val],
                        MirType {
                            data_type: data_type.clone(),
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
        }
    }

    /// Arithmetic and bitwise operators are computed in a promoted width
    /// (i64 for the integer kinds, f64 when a float takes part), and the
    /// result is then narrowed back to the type the expression carries.
    ///
    /// The parser records an explicit ascription in the operator's own type
    /// slot, so `(a % b) :f64` arrives here as an integer operation whose
    /// declared type is a double. Without the conversion the integer result
    /// would be stored in a double slot and read back as its own bit pattern.
    fn narrow_arithmetic_result(
        &mut self,
        value: MirValue,
        operator: &str,
        left: &Expression,
        right: &Expression,
        data_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        if !matches!(
            operator,
            "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
        ) {
            return value;
        }
        let left_ty = extract_data_type(left);
        let right_ty = extract_data_type(right);
        let natural = if is_float_dt(&left_ty) || is_float_dt(&right_ty) {
            if left_ty == DataType::F64 || right_ty == DataType::F64 {
                DataType::F64
            } else {
                DataType::F32
            }
        } else {
            DataType::I64
        };
        if *data_type != DataType::Unknown && super::stmt::needs_convert(&natural, data_type) {
            return self.emit_convert(value, &natural, data_type, loc);
        }
        value
    }

    /// Binds the payload identifiers of an enum variant pattern into the current
    /// block, loading each payload field out of the tagged match value before the
    /// case body is lowered. Must run with `self.current_block` set to the case block.
    pub(crate) fn bind_match_payloads(
        &mut self,
        match_val: &MirValue,
        enum_name: &str,
        variant_name: &str,
        payloads: &[Expression],
        loc: (usize, usize),
    ) {
        let full_name = format!(
            "{}.{}",
            crate::types::generics::canonical_instantiation_name(enum_name),
            variant_name
        );
        // The layout of a variant is keyed by the declaration. A generic enum
        // carries its type arguments inside its name, so the arguments have to
        // be dropped to find the declaration again.
        let base_name = format!(
            "{}.{}",
            super::pattern::nominal_base_name(enum_name),
            variant_name
        );
        let layout_key = if self.enum_payloads.contains_key(&full_name) {
            full_name.clone()
        } else {
            base_name.clone()
        };
        let payload_types: Vec<DataType> = self
            .enum_payloads
            .get(&layout_key)
            .map(|fields| fields.iter().map(|(_, t)| t.clone()).collect())
            .unwrap_or_default();
        for (i, payload) in payloads.iter().enumerate() {
            let binding = match payload {
                Expression::Identifier(id) => id.name.clone(),
                Expression::NamedArg { name, .. } => name.clone(),
                _ => continue,
            };
            let ptype = payload_types.get(i).cloned().unwrap_or(DataType::Unknown);
            let slot = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(slot),
                MirOp::Alloca(MirType {
                    data_type: ptype.clone(),
                }),
                loc,
            );
            let gep = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(gep),
                MirOp::Gep(
                    match_val.clone(),
                    vec![
                        MirValue::Const(MirConst::Int(0)),
                        MirValue::Const(MirConst::Int(1 + i as i64)),
                    ],
                    layout_key.clone(),
                ),
                loc,
            );
            let loaded = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(loaded),
                MirOp::Load(
                    MirValue::temp(gep),
                    MirType {
                        data_type: ptype.clone(),
                    },
                ),
                loc,
            );
            self.func.blocks[self.current_block].push(
                None,
                MirOp::Store(MirValue::temp(slot), MirValue::temp(loaded)),
                loc,
            );
            self.vars.insert(binding.clone(), slot);
            self.var_types.insert(binding.clone(), ptype);
        }
    }

    /// The empty value of a `maybe[T]`.
    ///
    /// The representation is unboxed: `{ i1 tag, T value }`, and the tag of
    /// the empty value is cleared. The struct is allocated zero-initialized
    /// and loaded, so the payload is the zero value of its own type.
    pub(crate) fn lower_maybe_none(&mut self, maybe_ty: &DataType, loc: (usize, usize)) -> MirValue {
        let struct_ty = MirType {
            data_type: maybe_ty.clone(),
        };
        let ptr = self.new_temp();
        self.func.blocks[self.current_block].push(Some(ptr), MirOp::Alloca(struct_ty.clone()), loc);
        let loaded = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(loaded),
            MirOp::Load(MirValue::temp(ptr), struct_ty.clone()),
            loc,
        );
        MirValue::temp(loaded)
    }

    /// Lower Maybe[T] builtin methods as inline struct operations.
    /// Unboxed representation: { i1 tag, T value } where tag=0 for None, 1 for Some.
    fn lower_maybe_builtin(
        &mut self,
        name: &str,
        args: Vec<MirValue>,
        data_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let maybe_val = &args[0]; // receiver
        let inner_ty = match data_type {
            DataType::Maybe { inner } => *inner.clone(),
            _ => DataType::Unknown,
        };
        let _struct_ty = MirType {
            data_type: DataType::Maybe {
                inner: Box::new(inner_ty.clone()),
            },
        };

        match name {
            "maybe.is.some" => {
                // Extract tag (index 0) and compare with 1
                let tag = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(tag),
                    MirOp::ExtractValue(maybe_val.clone(), maybe_val.clone(), vec![0]),
                    loc,
                );
                let is_some = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(is_some),
                    MirOp::ICmp(
                        MirCmp::Eq,
                        MirValue::temp(tag),
                        MirValue::Const(MirConst::Bool(true)),
                    ),
                    loc,
                );
                MirValue::temp(is_some)
            }
            "maybe.is.none" => {
                // Extract tag (index 0) and compare with 0
                let tag = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(tag),
                    MirOp::ExtractValue(maybe_val.clone(), maybe_val.clone(), vec![0]),
                    loc,
                );
                let is_none = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(is_none),
                    MirOp::ICmp(
                        MirCmp::Eq,
                        MirValue::temp(tag),
                        MirValue::Const(MirConst::Bool(false)),
                    ),
                    loc,
                );
                MirValue::temp(is_none)
            }
            "maybe.unwrap.i64" | "maybe.unwrap.str" | "maybe.unwrap.f64" | "maybe.unwrap.ptr" => {
                // Extract value (index 1) - assume Some (caller checks with ?)
                let value = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(value),
                    MirOp::ExtractValue(maybe_val.clone(), maybe_val.clone(), vec![1]),
                    loc,
                );
                MirValue::temp(value)
            }
            "maybe.unwrap.or.i64"
            | "maybe.unwrap.or.str"
            | "maybe.unwrap.or.f64"
            | "maybe.unwrap.or.ptr" => {
                // args[0] = maybe, args[1] = default
                // Extract tag, if 1 return value, else return default
                let default = &args[1];
                let tag = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(tag),
                    MirOp::ExtractValue(maybe_val.clone(), maybe_val.clone(), vec![0]),
                    loc,
                );
                let is_some = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(is_some),
                    MirOp::ICmp(
                        MirCmp::Eq,
                        MirValue::temp(tag),
                        MirValue::Const(MirConst::Bool(true)),
                    ),
                    loc,
                );
                // Extract value
                let value = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(value),
                    MirOp::ExtractValue(maybe_val.clone(), maybe_val.clone(), vec![1]),
                    loc,
                );
                // Use Select: is_some ? value : default
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::Select(
                        MirValue::temp(is_some),
                        MirValue::temp(value),
                        default.clone(),
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            _ => {
                debug_assert!(false, "unhandled Expression variant in lowering");
                MirValue::Const(MirConst::None)
            }
        }
    }
}

#[cfg(test)]
mod extern_ownership_tests {
    use std::collections::{HashMap, HashSet};

    use crate::compiler::mir::{MirConst, MirOp, MirValue, Ownership};
    use crate::parser::ast::Program;
    use crate::parser::parse;

    const EXTERN: &str =
        "extern fn rt_vecs_push_ptr: (list :vec[str], value :str) :vec[str] lib \"c\"\n";

    fn typed_program(source: &str) -> Program {
        let mut program = parse(source).expect("the program parses");
        crate::compiler::typeck::check_program_types(&mut program, source)
            .expect("the program type checks");
        program
    }

    /// The slots the program releases the vector from.
    ///
    /// A release of a vector is what frees it, and one vector must be freed
    /// once: a program that frees it twice ends with `double free detected
    /// in tcache 2`, and a program that never frees it leaks.
    ///
    /// The release of a slot that holds nothing is not a release: the
    /// runtime is asked to free a null pointer, and it does nothing. The
    /// walk of the code below therefore follows what each slot holds, and
    /// counts the releases of the slots that hold a value.
    fn vector_releases(program: &Program) -> usize {
        let mir = super::super::lower_program(program);
        let mut releases = 0;
        for function in &mir.functions {
            for block in &function.blocks {
                // What each temporary holds, and what each slot holds.
                let mut temps: HashMap<usize, bool> = HashMap::new();
                let mut slots: HashMap<usize, bool> = HashMap::new();
                for inst in &block.insts {
                    match &inst.op {
                        MirOp::Alloca(_) => {
                            if let Some(result) = inst.result {
                                slots.insert(result, false);
                            }
                        }
                        MirOp::Store(slot, value) => {
                            let holds = !matches!(value, MirValue::Const(MirConst::None));
                            if let MirValue::Temp(slot) = slot {
                                slots.insert(*slot, holds);
                            }
                            if let Some(result) = inst.result {
                                temps.insert(result, holds);
                            }
                        }
                        MirOp::Load(slot, _) => {
                            let holds = match slot {
                                MirValue::Temp(slot) => slots.get(slot).copied().unwrap_or(false),
                                _ => true,
                            };
                            if let Some(result) = inst.result {
                                temps.insert(result, holds);
                            }
                        }
                        MirOp::Call(_, _, _) => {
                            if let Some(result) = inst.result {
                                temps.insert(result, true);
                            }
                        }
                        MirOp::Drop(value, ownership) => {
                            if !matches!(ownership, Ownership::List | Ownership::VectorOfStrings) {
                                continue;
                            }
                            let holds = match value {
                                MirValue::Temp(temp) => temps.get(temp).copied().unwrap_or(true),
                                _ => true,
                            };
                            if holds {
                                releases += 1;
                            }
                        }
                        _ => {
                            if let Some(result) = inst.result {
                                temps.insert(result, true);
                            }
                        }
                    }
                }
            }
        }
        releases
    }

    /// The slots whose value is given up before the call to the extern.
    ///
    /// A slot that is emptied after it held a value is a slot whose value the
    /// caller does not own any more: the callee took the value over. That is
    /// what the move of a value with a single owner is.
    fn slots_cleared_before_the_call(program: &Program) -> HashSet<usize> {
        let mir = super::super::lower_program(program);
        let mut cleared = HashSet::new();
        for function in &mir.functions {
            for block in &function.blocks {
                // The slot each temporary was loaded from, and what each slot
                // holds.
                let mut loaded_from: HashMap<usize, usize> = HashMap::new();
                let mut holds: HashMap<usize, bool> = HashMap::new();
                for inst in &block.insts {
                    match &inst.op {
                        MirOp::Load(MirValue::Temp(slot), _) => {
                            if let Some(result) = inst.result {
                                loaded_from.insert(result, *slot);
                            }
                        }
                        MirOp::Store(MirValue::Temp(slot), value) => {
                            let had = holds.get(slot).copied().unwrap_or(false);
                            let now = !matches!(value, MirValue::Const(MirConst::None));
                            if had && !now {
                                cleared.insert(*slot);
                            }
                            holds.insert(*slot, now);
                        }
                        MirOp::Call(callee, args, _) => {
                            let MirValue::FunctionRef { name, .. } = callee else {
                                continue;
                            };
                            if name != "rt_vecs_push_ptr" {
                                continue;
                            }
                            let Some(MirValue::Temp(argument)) = args.first() else {
                                continue;
                            };
                            let Some(slot) = loaded_from.get(argument) else {
                                continue;
                            };
                            assert!(
                                cleared.contains(slot),
                                "the slot of the argument must be cleared before the call: the callee takes the vector over"
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
        cleared
    }

    #[test]
    fn an_extern_takes_the_vector_it_is_given_over() {
        // The vector is handed to the runtime, and the runtime hands the same
        // storage back. The binding the vector came from must not release it
        // as well: the allocation was freed twice, and the runtime said so
        // with `double free detected in tcache 2`.
        let source = format!(
            "{EXTERN}pub fn main: () {{\n    set made = [] :vec[str] mut\n    set pushed = rt_vecs_push_ptr(made, \"x\")\n}}\n"
        );
        let program = typed_program(&source);
        slots_cleared_before_the_call(&program);
        assert_eq!(
            vector_releases(&program),
            1,
            "the vector must be released once, by the binding that holds the result"
        );
    }

    #[test]
    fn a_rebind_does_not_release_the_vector_the_call_took_over() {
        // `set result = rt_vecs_push_ptr(result, name)` stores the vector the
        // call answers in the slot that already holds it. Releasing the old
        // value first freed the very pointer that was about to be stored:
        // the length of the vector came back as garbage, and the process died
        // with a double free.
        let source = format!(
            "{EXTERN}pub fn main: () {{\n    set result = [] :vec[str] mut\n    set result = rt_vecs_push_ptr(result, \"x\")\n}}\n"
        );
        let program = typed_program(&source);
        slots_cleared_before_the_call(&program);
        assert_eq!(
            vector_releases(&program),
            1,
            "the vector must be released once, by the slot that holds the result"
        );
    }

    #[test]
    fn a_function_of_mire_is_handed_the_vector_the_same_way() {
        // The rule is the parameter, and not the kind of the function: a
        // function of Mire that takes a vector by value takes it over too.
        let source = "pub fn push: (list :vec[str], value :str) :vec[str] { return list }\n\
                      pub fn main: () {\n\
                      \x20   set made = [] :vec[str] mut\n\
                      \x20   set pushed = push(made, \"x\")\n\
                      }\n";
        let program = typed_program(source);
        assert_eq!(
            vector_releases(&program),
            1,
            "the vector must be released once, by the binding that holds the result"
        );
    }

    #[test]
    fn the_use_of_a_vector_after_the_call_is_rejected() {
        // The borrow checker reads the parameter of the extern the way it
        // reads the parameter of a function of Mire, and the two agree: the
        // vector is moved into the call, and the program cannot use it after.
        let source = format!(
            "{EXTERN}pub fn len_of: (v :&vec[str]) :i64 {{ return 0 }}\n\
             pub fn main: () {{\n\
             \x20   set made = [] :vec[str] mut\n\
             \x20   set pushed = rt_vecs_push_ptr(made, \"x\")\n\
             \x20   set n = len_of(made)\n\
             }}\n"
        );
        let program = typed_program(&source);
        let model = crate::compiler::semantic::analyze_program(&program);
        let error = crate::compiler::borrowck::check_program(&program, &model)
            .expect_err("the use of the vector after the call must be rejected");
        assert!(
            error.to_string().contains("move"),
            "the error must name the move: {error}"
        );
    }
}
