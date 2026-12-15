//! The lowering of a trait object: `own::(value) :dyn Skill`.
//!
//! A trait object is a pair of pointers: the payload, and the vtable of the
//! methods of the skill. The vtable is an array of function values, one per
//! method of the skill, in the order the skill declares them. A call through
//! the object reads the slot of the method and calls it with the payload as
//! the receiver.
//!
//! The construction is explicit: a value is never turned into a trait object
//! on its own. `own::(value) :dyn Skill` is the only way to build one, and
//! the type checker refuses it when the payload does not implement the skill.

use super::MirLower;
use crate::compiler::mir::*;
use crate::parser::ast::{DataType, Expression, Identifier};

/// The LLVM shape of a trait object: the payload and the vtable.
pub(super) const DYN_OBJECT_TYPE: &str = "{ ptr, ptr }";

/// The LLVM shape of one slot of a vtable.
///
/// A slot holds a function value: the code pointer of the implementation and
/// the environment it captured. A method of a skill has no environment of its
/// own, so the second half of the slot is always null. Keeping the shape of a
/// function value means a dynamic call goes through the same path as a call
/// through a closure.
const DYN_SLOT_TYPE: &str = "{ ptr, ptr }";

/// The size in bytes of one slot of a vtable.
const DYN_SLOT_SIZE: i64 = 16;

/// The size in bytes of a trait object: the payload and the vtable.
const DYN_OBJECT_SIZE: i64 = 16;

impl MirLower {
    /// Builds a trait object out of a payload.
    ///
    /// The payload keeps its own representation: a struct is already a
    /// pointer to a heap block, and the object takes that block over. A plain
    /// value is copied into a block of its own.
    pub(crate) fn lower_dyn_object(
        &mut self,
        payload_expr: Option<&Expression>,
        trait_name: &str,
        loc: (usize, usize),
    ) -> MirValue {
        let payload_type = payload_expr
            .map(super::types::extract_data_type)
            .unwrap_or(DataType::Unknown);
        let payload_value = payload_expr
            .map(|expr| self.lower_expression(expr))
            .unwrap_or(MirValue::Const(MirConst::None));

        let data_ptr = if super::types::is_pointer_valued_type(&payload_type) {
            payload_value
        } else {
            // A plain value is copied into a block the object owns.
            let size = super::types::size_of_type(&payload_type, &self.struct_types).max(8);
            let block = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(block),
                MirOp::Call(
                    MirValue::FunctionRef {
                        name: "rt_alloc".to_string(),
                        env: Box::new(MirValue::Const(MirConst::None)),
                    },
                    vec![MirValue::Const(MirConst::Int(size))],
                    MirType {
                        data_type: DataType::Pointer(Box::new(payload_type.clone())),
                    },
                ),
                loc,
            );
            self.func.blocks[self.current_block].push(
                None,
                MirOp::Store(MirValue::temp(block), payload_value),
                loc,
            );
            MirValue::temp(block)
        };

        let vtable_ptr = self.lower_dyn_vtable(&payload_type, trait_name, loc);

        // The object itself: a block of { payload, vtable }. It lives on the
        // heap because a trait object is a value that outlives the statement
        // that built it, and a local of the enclosing function would not.
        let object = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(object),
            MirOp::Call(
                MirValue::FunctionRef {
                    name: "rt_alloc".to_string(),
                    env: Box::new(MirValue::Const(MirConst::None)),
                },
                vec![MirValue::Const(MirConst::Int(DYN_OBJECT_SIZE))],
                MirType {
                    data_type: DataType::Pointer(Box::new(DataType::Unknown)),
                },
            ),
            loc,
        );
        let data_field = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(data_field),
            MirOp::Gep(
                MirValue::temp(object),
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(0)),
                ],
                DYN_OBJECT_TYPE.to_string(),
            ),
            loc,
        );
        self.func.blocks[self.current_block].push(
            None,
            MirOp::Store(MirValue::temp(data_field), data_ptr),
            loc,
        );
        let vtable_field = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(vtable_field),
            MirOp::Gep(
                MirValue::temp(object),
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(1)),
                ],
                DYN_OBJECT_TYPE.to_string(),
            ),
            loc,
        );
        self.func.blocks[self.current_block].push(
            None,
            MirOp::Store(MirValue::temp(vtable_field), vtable_ptr),
            loc,
        );
        MirValue::temp(object)
    }

    /// Builds the vtable of a trait object: one slot per method of the skill,
    /// in the order the skill declares them.
    fn lower_dyn_vtable(
        &mut self,
        payload_type: &DataType,
        trait_name: &str,
        loc: (usize, usize),
    ) -> MirValue {
        let methods = self.trait_methods.get(trait_name).cloned().unwrap_or_default();
        let vtable = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(vtable),
            MirOp::Call(
                MirValue::FunctionRef {
                    name: "rt_alloc".to_string(),
                    env: Box::new(MirValue::Const(MirConst::None)),
                },
                vec![MirValue::Const(MirConst::Int(
                    (methods.len() as i64) * DYN_SLOT_SIZE,
                ))],
                MirType {
                    data_type: DataType::Pointer(Box::new(DataType::Unknown)),
                },
            ),
            loc,
        );

        let concrete = match payload_type {
            DataType::StructNamed(name) | DataType::EnumNamed(name) => name
                .split_once('[')
                .map(|(base, _)| base.to_string())
                .unwrap_or_else(|| name.clone()),
            _ => String::new(),
        };
        let vtable_type = format!("[{} x {}]", methods.len().max(1), DYN_SLOT_TYPE);

        for (index, method) in methods.iter().enumerate() {
            let implementation = self
                .method_map
                .get(&concrete)
                .and_then(|methods| methods.get(&method.name))
                .cloned();
            let Some(implementation) = implementation else {
                // The type checker refuses a payload that does not implement
                // the skill, so this cannot happen. A null slot keeps the
                // table well formed if it ever does.
                continue;
            };
            let slot = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(slot),
                MirOp::Gep(
                    MirValue::temp(vtable),
                    vec![
                        MirValue::Const(MirConst::Int(0)),
                        MirValue::Const(MirConst::Int(index as i64)),
                    ],
                    vtable_type.clone(),
                ),
                loc,
            );
            // A slot holds a function value: the implementation and the
            // environment it captured. A method of a skill captures nothing,
            // so the environment is null.
            self.func.blocks[self.current_block].push(
                None,
                MirOp::Store(
                    MirValue::temp(slot),
                    MirValue::FunctionRef {
                        name: implementation,
                        env: Box::new(MirValue::Const(MirConst::None)),
                    },
                ),
                loc,
            );
        }
        MirValue::temp(vtable)
    }

    /// Calls a method of a skill through a trait object.
    ///
    /// The call reads the slot of the method out of the vtable of the object
    /// and calls it with the payload of the object as the receiver. The
    /// implementation that runs is the one the payload carries, so the same
    /// call site reaches a different method for a different payload.
    pub(crate) fn lower_dyn_call(
        &mut self,
        receiver_name: &str,
        method_name: &str,
        trait_name: &str,
        args: &[Expression],
        return_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let object = self.lower_expression(&Expression::Identifier(Identifier {
            name: receiver_name.to_string(),
            data_type: DataType::Unknown,
            line: 0,
            column: 0,
        }));
        self.lower_dyn_call_value(object, method_name, trait_name, args, return_type, loc)
    }

    /// Calls a method of a skill through a trait object the caller already
    /// holds.
    ///
    /// The object is a value, not a name: the loop over an iterable holds the
    /// cursor of the iteration in a temporary and calls it without naming it.
    pub(crate) fn lower_dyn_call_value(
        &mut self,
        object: MirValue,
        method_name: &str,
        trait_name: &str,
        args: &[Expression],
        return_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let methods = self.trait_methods.get(trait_name).cloned().unwrap_or_default();
        let Some(index) = methods.iter().position(|m| m.name == method_name) else {
            // The type checker refuses a call to a method the skill does not
            // declare, so this cannot happen.
            return MirValue::Const(MirConst::None);
        };

        // The payload: what the method is called on.
        let payload_field = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(payload_field),
            MirOp::Gep(
                object.clone(),
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(0)),
                ],
                DYN_OBJECT_TYPE.to_string(),
            ),
            loc,
        );
        let payload = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(payload),
            MirOp::Load(
                MirValue::temp(payload_field),
                MirType {
                    data_type: DataType::Pointer(Box::new(DataType::Unknown)),
                },
            ),
            loc,
        );

        // The vtable of the object.
        let vtable_field = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(vtable_field),
            MirOp::Gep(
                object,
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(1)),
                ],
                DYN_OBJECT_TYPE.to_string(),
            ),
            loc,
        );
        let vtable = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(vtable),
            MirOp::Load(
                MirValue::temp(vtable_field),
                MirType {
                    data_type: DataType::Pointer(Box::new(DataType::Unknown)),
                },
            ),
            loc,
        );

        // The slot of the method.
        let vtable_type = format!("[{} x {}]", methods.len().max(1), DYN_SLOT_TYPE);
        let slot = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(slot),
            MirOp::Gep(
                MirValue::temp(vtable),
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(index as i64)),
                ],
                vtable_type,
            ),
            loc,
        );
        let entry = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(entry),
            MirOp::Load(
                MirValue::temp(slot),
                MirType {
                    data_type: DataType::Function,
                },
            ),
            loc,
        );

        let mut call_args = vec![MirValue::temp(payload)];
        call_args.extend(self.lower_call_args(method_name, args));

        let result = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(result),
            MirOp::Call(
                MirValue::temp(entry),
                call_args,
                MirType {
                    data_type: return_type.clone(),
                },
            ),
            loc,
        );
        MirValue::temp(result)
    }
}
