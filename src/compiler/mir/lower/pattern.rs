// Match patterns are control flow, not decoration.
//
// The parser keeps a pattern in the AST as an `Expression::Call` with one of
// the reserved names `__match_or`, `__match_range` and `__match_guard`, and
// this module turns that tree into MIR:
//
//   * `lower_match_pattern` produces the boolean condition that says whether
//     the arm applies. It runs in the arm's check block, before the arm is
//     entered.
//   * `bind_match_pattern_vars` produces the names the arm introduces. It
//     runs in the arm's own block, after the arm was selected.
//
// The split is not a detail. A payload field only exists in the tagged struct
// of the variant that matched: the enum is lowered as one struct per variant,
// and the struct of a variant that did not match has no room for the field.
// Loading a payload before the test would read past the end of the allocation
// on every arm that did not match.

use super::MirLower;
use crate::compiler::mir::{MirCmp, MirConst, MirOp, MirType, MirValue};
use crate::parser::ast::{DataType, Expression, Identifier, Literal};
use std::collections::HashSet;

/// The base name of a nominal type: `Opt[i64]` -> `Opt`.
///
/// A generic type carries its arguments inside its name. The tables of the
/// lowering are keyed by the declaration, so the arguments have to be dropped
/// to find the declaration again.
pub(crate) fn nominal_base_name(name: &str) -> &str {
    name.split_once('[').map(|(base, _)| base).unwrap_or(name)
}

/// The guard of a match arm, when the arm has one.
///
/// The parser wraps a guarded arm in `__match_guard(pattern, guard)`.
pub(crate) fn match_arm_guard(pattern: &Expression) -> Option<&Expression> {
    match pattern {
        Expression::Call { name, args, .. } if name == "__match_guard" && args.len() == 2 => {
            Some(&args[1])
        }
        _ => None,
    }
}

impl MirLower {
    /// Lowers a match pattern into the condition that selects the arm.
    ///
    /// The condition is emitted into the current block and returned as an
    /// `i1` value. A guarded arm yields the condition of the pattern alone:
    /// the guard decides later, once the names of the pattern are bound.
    pub(crate) fn lower_match_pattern(
        &mut self,
        pattern: &Expression,
        match_val: &MirValue,
        value_type: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        match pattern {
            // A binding pattern accepts every value. The name itself is
            // materialized by `bind_match_pattern_vars`.
            Expression::Identifier(_) | Expression::Tuple { .. } => {
                MirValue::Const(MirConst::Bool(true))
            }
            Expression::Literal { lit, .. } => {
                let literal = self.lower_literal(lit);
                self.emit_pattern_equality(match_val, &literal, lit, loc)
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                ..
            }
            | Expression::EnumVariantPath {
                enum_name,
                variant_name,
                ..
            } => self.emit_variant_test(match_val, enum_name, variant_name, loc),
            Expression::Call { name, args, .. } if name == "__match_or" && args.len() == 2 => {
                let left = self.lower_match_pattern(&args[0], match_val, value_type, loc);
                let right = self.lower_match_pattern(&args[1], match_val, value_type, loc);
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::Or(left, right),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "__match_range" && args.len() == 2 => {
                let start = self.lower_expression(&args[0]);
                let end = self.lower_expression(&args[1]);
                // The range is inclusive on both ends: `start <= value <= end`.
                let above = self.emit_comparison(MirCmp::Ge, match_val.clone(), start, loc);
                let below = self.emit_comparison(MirCmp::Le, match_val.clone(), end, loc);
                let result = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(result),
                    MirOp::And(above, below),
                    loc,
                );
                MirValue::temp(result)
            }
            Expression::Call { name, args, .. } if name == "__match_guard" && !args.is_empty() => {
                // The guard runs after the arm was entered, because it may read
                // the names the pattern binds. The condition of a guarded arm
                // is the condition of the pattern it guards.
                self.lower_match_pattern(&args[0], match_val, value_type, loc)
            }
            // An unknown pattern shape matches everything. The arm still runs,
            // it just does not filter.
            _ => MirValue::Const(MirConst::Bool(true)),
        }
    }

    /// Materializes the names a match pattern introduces.
    ///
    /// The bindings are written into the current block, which is the block of
    /// the arm. `bound` collects the names that were already introduced by
    /// this pattern, so an or-pattern that binds the same name on both sides
    /// keeps a single binding.
    pub(crate) fn bind_match_pattern_vars(
        &mut self,
        pattern: &Expression,
        match_val: &MirValue,
        value_type: &DataType,
        loc: (usize, usize),
        bound: &mut HashSet<String>,
    ) {
        match pattern {
            Expression::Identifier(Identifier { name, .. }) => {
                if name == "_" || !bound.insert(name.clone()) {
                    return;
                }
                let slot = self.new_temp();
                self.func.blocks[self.current_block].push(
                    Some(slot),
                    MirOp::Alloca(MirType {
                        data_type: value_type.clone(),
                    }),
                    loc,
                );
                self.func.blocks[self.current_block].push(
                    None,
                    MirOp::Store(MirValue::temp(slot), match_val.clone()),
                    loc,
                );
                self.vars.insert(name.clone(), slot);
                self.var_types.insert(name.clone(), value_type.clone());
            }
            Expression::Tuple { elements, .. } => {
                let element_types = match value_type {
                    DataType::Tuple { elements } => elements.clone(),
                    _ => vec![DataType::Unknown; elements.len()],
                };
                for (index, element) in elements.iter().enumerate() {
                    let element_type = element_types
                        .get(index)
                        .cloned()
                        .unwrap_or(DataType::Unknown);
                    let extracted = self.new_temp();
                    self.func.blocks[self.current_block].push(
                        Some(extracted),
                        MirOp::ExtractValue(
                            match_val.clone(),
                            match_val.clone(),
                            vec![index],
                        ),
                        loc,
                    );
                    self.bind_match_pattern_vars(
                        element,
                        &MirValue::temp(extracted),
                        &element_type,
                        loc,
                        bound,
                    );
                }
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                ..
            } => {
                self.bind_match_payloads(match_val, enum_name, variant_name, payloads, loc);
                for payload in payloads {
                    if let Expression::Identifier(Identifier { name, .. }) = payload {
                        bound.insert(name.clone());
                    }
                }
            }
            Expression::Call { name, args, .. } if name == "__match_or" => {
                for arg in args.iter() {
                    self.bind_match_pattern_vars(arg, match_val, value_type, loc, bound);
                }
            }
            Expression::Call { name, args, .. } if name == "__match_guard" => {
                if let Some(inner) = args.first() {
                    self.bind_match_pattern_vars(inner, match_val, value_type, loc, bound);
                }
            }
            _ => {}
        }
    }

    /// Emits a comparison and returns its `i1` result.
    fn emit_comparison(
        &mut self,
        comparison: MirCmp,
        lhs: MirValue,
        rhs: MirValue,
        loc: (usize, usize),
    ) -> MirValue {
        let result = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(result),
            MirOp::ICmp(comparison, lhs, rhs),
            loc,
        );
        MirValue::temp(result)
    }

    /// Emits the equality test of a literal pattern.
    ///
    /// A string pattern compares the text and not the address: two strings
    /// with the same content live at different addresses.
    fn emit_pattern_equality(
        &mut self,
        lhs: &MirValue,
        rhs: &MirValue,
        lit: &Literal,
        loc: (usize, usize),
    ) -> MirValue {
        if matches!(lit, Literal::Str(_)) {
            let compared = self.new_temp();
            self.func.blocks[self.current_block].push(
                Some(compared),
                MirOp::Call(
                    MirValue::Global("strcmp".to_string()),
                    vec![lhs.clone(), rhs.clone()],
                    MirType {
                        data_type: DataType::I32,
                    },
                ),
                loc,
            );
            return self.emit_comparison(
                MirCmp::Eq,
                MirValue::temp(compared),
                MirValue::Const(MirConst::Int(0)),
                loc,
            );
        }
        self.emit_comparison(MirCmp::Eq, lhs.clone(), rhs.clone(), loc)
    }

    /// Emits the test that tells whether the matched value holds the variant.
    ///
    /// An enum is lowered as one tagged struct per variant: the discriminant
    /// is the first field, the payload fields follow it.
    fn emit_variant_test(
        &mut self,
        match_val: &MirValue,
        enum_name: &str,
        variant_name: &str,
        loc: (usize, usize),
    ) -> MirValue {
        let base = nominal_base_name(enum_name);
        let discriminant = self
            .enum_types
            .get(base)
            .and_then(|variants| {
                variants
                    .iter()
                    .find(|(name, _)| name == variant_name)
                    .map(|(_, index)| *index as i64)
            })
            .unwrap_or(0);
        // The tagged struct of the variant is looked up under the name the
        // declaration uses; a generic enum may have been instantiated under a
        // name that carries its type arguments.
        let full_name = format!(
            "{}.{}",
            crate::types::generics::canonical_instantiation_name(enum_name),
            variant_name
        );
        let base_name = format!("{}.{}", base, variant_name);
        let struct_name = if self.struct_types.contains_key(&full_name) {
            full_name
        } else {
            base_name
        };
        let disc_gep = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(disc_gep),
            MirOp::Gep(
                match_val.clone(),
                vec![
                    MirValue::Const(MirConst::Int(0)),
                    MirValue::Const(MirConst::Int(0)),
                ],
                struct_name,
            ),
            loc,
        );
        let disc = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(disc),
            MirOp::Load(
                MirValue::temp(disc_gep),
                MirType {
                    data_type: DataType::I64,
                },
            ),
            loc,
        );
        self.emit_comparison(
            MirCmp::Eq,
            MirValue::temp(disc),
            MirValue::Const(MirConst::Int(discriminant)),
            loc,
        )
    }
}
