//! The skills of iteration: `Iterator` and `Iterable`.
//!
//! `Iterator` advances a cursor and `Iterable` hands one out. The compiler
//! knows both, so a program implements them for its own types without
//! declaring them first.
//!
//! The item of an iteration is not written twice: the implementation of
//! `Iterator` says what its `next` answers (`maybe[i64]` says the item is an
//! `i64`), and the implementation of `Iterable` says what its `iter` answers
//! (a cursor of that item).

use super::*;
use crate::types::iteration::{ITERABLE, ITERATOR};

impl TypeChecker {
    /// The item an implementation of a skill of iteration yields.
    ///
    /// The item is read out of the implementation: the `next` of an `Iterator`
    /// answers `maybe[item]`, and the `iter` of an `Iterable` answers a
    /// cursor — a trait object of `Iterator`, or a concrete type that
    /// implements it.
    pub(super) fn skill_item_type(&self, type_name: &str, skill: &str) -> Option<DataType> {
        let method_name = match skill {
            ITERATOR => "next",
            ITERABLE => "iter",
            _ => return None,
        };
        let sig = self
            .functions
            .get(&format!("{}::{}::{}", skill, type_name, method_name))?;
        match &sig.return_type {
            DataType::Maybe { inner } => Some((**inner).clone()),
            DataType::DynTrait {
                trait_name,
                type_args,
            } if trait_name == ITERATOR => type_args.first().cloned(),
            DataType::StructNamed(cursor) | DataType::EnumNamed(cursor) => {
                self.skill_item_type(cursor, ITERATOR)
            }
            _ => None,
        }
    }

    /// The item a `for` over the type yields.
    ///
    /// `None` when the type is not an iterable: the loop then falls back to
    /// the collections the language knows (a vector, an array, a string).
    pub(super) fn iteration_item_type(&self, iter_type: &DataType) -> Option<DataType> {
        match iter_type {
            DataType::DynTrait {
                trait_name,
                type_args,
            } if trait_name == ITERABLE => type_args.first().cloned(),
            DataType::StructNamed(name) | DataType::EnumNamed(name) => {
                let base = Self::split_nominal_type_args(name).0.to_string();
                let skills = self.impl_traits.get(&base)?;
                if !skills.contains(ITERABLE) {
                    return None;
                }
                self.skill_item_type(name, ITERABLE)
                    .or_else(|| self.skill_item_type(&base, ITERABLE))
            }
            _ => None,
        }
    }

    /// Binds the type argument of a skill of iteration from a concrete cursor.
    ///
    /// The declaration of `Iterable` asks for a trait object of `Iterator`,
    /// and an implementation may answer a concrete cursor instead. The item
    /// of the skill is then the item of that cursor.
    pub(super) fn infer_cursor_binding(
        &self,
        required: &DataType,
        implemented: &DataType,
        bindings: &mut HashMap<String, DataType>,
    ) {
        let DataType::DynTrait {
            trait_name,
            type_args,
        } = required
        else {
            return;
        };
        if trait_name != ITERATOR {
            return;
        }
        let Some(DataType::Generic(name)) = type_args.first() else {
            return;
        };
        let Some(concrete) = implemented
            .struct_name()
            .or_else(|| implemented.enum_name())
        else {
            return;
        };
        let Some(item) = self.skill_item_type(concrete, ITERATOR) else {
            return;
        };
        bindings.entry(name.clone()).or_insert(item);
    }

    /// Whether a concrete cursor answers the skill the declaration asks for.
    ///
    /// The declaration of `Iterable` asks for a trait object of `Iterator`,
    /// but an implementation may answer a concrete cursor that implements the
    /// skill. The loop over the collection then reaches the cursor directly,
    /// and not through the vtable of an object.
    pub(super) fn concrete_cursor_matches(
        &self,
        required: &DataType,
        implemented: &DataType,
    ) -> bool {
        let DataType::DynTrait {
            trait_name,
            type_args,
        } = required
        else {
            return false;
        };
        let Some(concrete_name) = implemented
            .struct_name()
            .or_else(|| implemented.enum_name())
        else {
            return false;
        };
        if !self.type_implements_skill(implemented, trait_name) {
            return false;
        }
        let Some(required_item) = type_args.first() else {
            return true;
        };
        match self.skill_item_type(concrete_name, trait_name) {
            Some(item) => &item == required_item,
            None => true,
        }
    }
}
