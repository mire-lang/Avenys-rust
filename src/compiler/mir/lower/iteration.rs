//! The lowering of a loop over an iterable.
//!
//! A collection that implements `Iterable` hands out a cursor, and the cursor
//! implements `Iterator`: the loop asks the cursor for the next item until it
//! answers that there is none.
//!
//! When the type of the collection is known the cursor is a concrete value
//! and the call reaches the implementation directly. When the collection is a
//! trait object the call goes through the vtable of the object, because the
//! implementation behind it is only known at run time.

use super::MirLower;
use crate::compiler::mir::*;
use crate::parser::ast::{DataType, Expression, Statement};
use crate::types::iteration::{ITERABLE, ITERATOR};

/// How a loop reaches the items of an iterable.
pub(crate) struct IterationPlan {
    /// The symbol of the `iter` method, when the collection has a concrete
    /// type. `None` means the collection is a trait object and the call goes
    /// through its vtable.
    pub iter_symbol: Option<String>,
    /// The type of the cursor.
    pub cursor_type: DataType,
    /// The symbol of the `next` method, when the cursor has a concrete type.
    /// `None` means the cursor is a trait object.
    pub next_symbol: Option<String>,
    /// The type of the items.
    pub item_type: DataType,
}

impl MirLower {
    /// How a loop over the type reaches its items.
    ///
    /// `None` when the type is not an iterable: the loop then falls back to
    /// the collections the language knows.
    pub(crate) fn iteration_plan(&self, iterable_type: &DataType) -> Option<IterationPlan> {
        match iterable_type {
            DataType::DynTrait {
                trait_name,
                type_args,
            } if trait_name == ITERABLE => {
                let item_type = type_args.first().cloned()?;
                Some(IterationPlan {
                    iter_symbol: None,
                    cursor_type: DataType::DynTrait {
                        trait_name: ITERATOR.to_string(),
                        type_args: vec![item_type.clone()],
                    },
                    next_symbol: None,
                    item_type,
                })
            }
            DataType::StructNamed(name) | DataType::EnumNamed(name) => {
                let base = name
                    .split_once('[')
                    .map(|(b, _)| b.to_string())
                    .unwrap_or_else(|| name.clone());
                let iter = self
                    .skill_methods
                    .get(&(ITERABLE.to_string(), base.clone()))?;
                let iter_method = iter.get("iter")?;
                let cursor_type = iter_method.return_type.clone();
                let (next_symbol, item_type) = match &cursor_type {
                    DataType::DynTrait {
                        trait_name,
                        type_args,
                    } if trait_name == ITERATOR => (None, type_args.first().cloned()?),
                    DataType::StructNamed(cursor) | DataType::EnumNamed(cursor) => {
                        let cursor_base = cursor
                            .split_once('[')
                            .map(|(b, _)| b.to_string())
                            .unwrap_or_else(|| cursor.clone());
                        let next = self
                            .skill_methods
                            .get(&(ITERATOR.to_string(), cursor_base))?
                            .get("next")?;
                        let DataType::Maybe { inner } = &next.return_type else {
                            return None;
                        };
                        (Some(next.symbol.clone()), (**inner).clone())
                    }
                    _ => return None,
                };
                Some(IterationPlan {
                    iter_symbol: Some(iter_method.symbol.clone()),
                    cursor_type,
                    next_symbol,
                    item_type,
                })
            }
            _ => None,
        }
    }

    /// Lowers a loop over an iterable.
    ///
    /// The collection is not consumed: the loop reads it and leaves it alone,
    /// so the program may use it again after the loop.
    pub(crate) fn lower_iteration_loop(
        &mut self,
        plan: &IterationPlan,
        iterable: &Expression,
        variable: &str,
        index: Option<&String>,
        body: &[Statement],
        loc: (usize, usize),
    ) {
        let iterable_value = self.lower_expression(iterable);

        // The cursor of the iteration.
        let cursor = match &plan.iter_symbol {
            Some(symbol) => {
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::FunctionRef {
                            name: symbol.clone(),
                            env: Box::new(MirValue::Const(MirConst::None)),
                        },
                        vec![iterable_value],
                        MirType {
                            data_type: plan.cursor_type.clone(),
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            None => self.lower_dyn_call_value(
                iterable_value,
                "iter",
                ITERABLE,
                &[],
                &plan.cursor_type,
                loc,
            ),
        };

        // The counter of the loop, for the index the loop may bind.
        let index_ptr = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(index_ptr),
            MirOp::Alloca(MirType {
                data_type: DataType::I64,
            }),
            loc,
        );
        self.func.blocks[self.current_block].push(
            None,
            MirOp::Store(MirValue::temp(index_ptr), MirValue::Const(MirConst::Int(0))),
            loc,
        );

        let maybe_type = DataType::Maybe {
            inner: Box::new(plan.item_type.clone()),
        };

        let loop_block = self.new_block("for_loop");
        let body_block = self.new_block("for_body");
        let inc_block = self.new_block("for_inc");
        let end_block = self.new_block("for_end");

        // The loop asks the cursor for the next item.
        self.func.blocks[self.current_block].terminator = MirTerminator::Br(loop_block);
        self.current_block = loop_block;
        let maybe = match &plan.next_symbol {
            Some(symbol) => {
                let result = self.new_temp();
                self.func.blocks[loop_block].push(
                    Some(result),
                    MirOp::Call(
                        MirValue::FunctionRef {
                            name: symbol.clone(),
                            env: Box::new(MirValue::Const(MirConst::None)),
                        },
                        vec![cursor.clone()],
                        MirType {
                            data_type: maybe_type.clone(),
                        },
                    ),
                    loc,
                );
                MirValue::temp(result)
            }
            None => self.lower_dyn_call_value(
                cursor.clone(),
                "next",
                ITERATOR,
                &[],
                &maybe_type,
                loc,
            ),
        };

        // The tag of the `maybe`: the loop ends when the cursor answers that
        // there is no item left.
        let tag = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(tag),
            MirOp::ExtractValue(maybe.clone(), maybe.clone(), vec![0]),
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
        self.func.blocks[self.current_block].terminator =
            MirTerminator::BrCond(MirValue::temp(is_some), body_block, end_block);

        // The body of the loop, with the item bound to the name of the loop.
        self.current_block = body_block;
        let item = self.new_temp();
        self.func.blocks[body_block].push(
            Some(item),
            MirOp::ExtractValue(maybe.clone(), maybe.clone(), vec![1]),
            loc,
        );

        let var_ptr = self.new_temp();
        self.func.blocks[body_block].push(
            Some(var_ptr),
            MirOp::Alloca(MirType {
                data_type: plan.item_type.clone(),
            }),
            loc,
        );
        self.vars.insert(variable.to_string(), var_ptr);
        self.var_types.insert(variable.to_string(), plan.item_type.clone());
        self.func.blocks[body_block].push(
            None,
            MirOp::Store(MirValue::temp(var_ptr), MirValue::temp(item)),
            loc,
        );

        if let Some(index_name) = index {
            self.vars.insert(index_name.clone(), index_ptr);
            self.var_types.insert(index_name.clone(), DataType::I64);
        }

        self.loop_stack.push((inc_block, end_block, self.scope_stack.len()));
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

        // The counter of the loop moves on.
        self.current_block = inc_block;
        let old_index = self.new_temp();
        self.func.blocks[inc_block].push(
            Some(old_index),
            MirOp::Load(
                MirValue::temp(index_ptr),
                MirType {
                    data_type: DataType::I64,
                },
            ),
            loc,
        );
        let new_index = self.new_temp();
        self.func.blocks[inc_block].push(
            Some(new_index),
            MirOp::Add(MirValue::temp(old_index), MirValue::Const(MirConst::Int(1))),
            loc,
        );
        self.func.blocks[inc_block].push(
            None,
            MirOp::Store(MirValue::temp(index_ptr), MirValue::temp(new_index)),
            loc,
        );
        self.func.blocks[inc_block].terminator = MirTerminator::Br(loop_block);

        self.current_block = end_block;
    }
}
