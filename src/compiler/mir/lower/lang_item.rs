//! The lowering of an operator that a type of the program defines.
//!
//! An operator is not a primitive of the language: it is the call of a method
//! of a skill. `a + b` is `Add::add(a, b)`, and the `Add` skill is a language
//! item: the compiler knows it, so a program may implement it for its own
//! types without declaring the skill first.
//!
//! The built-in arithmetic of the primitive types does not go through this
//! path: `1 + 2` is still an integer addition. The desugaring only happens
//! when the left operand is a type that implements the skill of the
//! operator.

use super::MirLower;
use crate::compiler::mir::*;
use crate::parser::ast::{DataType, Expression};

impl MirLower {
    /// Lowers an operator that the left operand's type defines.
    ///
    /// Returns `None` when the type does not implement the skill of the
    /// operator, and then the caller lowers the built-in arithmetic.
    pub(crate) fn lower_lang_item_binary(
        &mut self,
        operator: &str,
        left: &Expression,
        right: &Expression,
        result_type: &DataType,
        loc: (usize, usize),
    ) -> Option<MirValue> {
        let lang = crate::types::lang_items::operator_lang_item(operator)?;
        let left_type = super::types::extract_data_type(left);
        let type_name = match &left_type {
            DataType::StructNamed(name) | DataType::EnumNamed(name) => name.clone(),
            _ => return None,
        };
        let base = type_name
            .split_once('[')
            .map(|(b, _)| b.to_string())
            .unwrap_or_else(|| type_name.clone());
        // A generic type is registered under the name it was written with,
        // and a plain one under its own name. Both may carry the skill.
        let implementation = [type_name.clone(), base]
            .iter()
            .find_map(|candidate| {
                self.skill_methods
                    .get(&(lang.skill.to_string(), candidate.clone()))
                    .and_then(|methods| methods.get(lang.method))
                    .map(|method| method.symbol.clone())
            })?;

        let receiver = self.lower_expression(left);
        let operand = self.lower_expression(right);
        let result = self.new_temp();
        let last = self.current_block;
        self.func.blocks[last].push(
            Some(result),
            MirOp::Call(
                MirValue::FunctionRef {
                    name: implementation,
                    env: Box::new(MirValue::Const(MirConst::None)),
                },
                vec![receiver, operand],
                MirType {
                    data_type: result_type.clone(),
                },
            ),
            loc,
        );
        Some(MirValue::temp(result))
    }
}
