//! The skills of iteration: `Iterator` and `Iterable`.
//!
//! The compiler knows them, the way it knows the skills of the operators, so
//! a program implements them for its own types without declaring them first.
//!
//! `Iterator` advances a cursor: `next` takes the cursor mutably and answers
//! `some(item)` while the cursor has an item left, and `none` when it is
//! exhausted. `Iterable` hands out a cursor: `iter` takes the collection and
//! answers the cursor.
//!
//! The type argument of both is the item the iteration yields.

use crate::parser::ast::{DataType, TraitMethodSig};

/// The name of the skill that advances a cursor.
pub const ITERATOR: &str = "Iterator";

/// The name of the skill that hands out a cursor.
pub const ITERABLE: &str = "Iterable";

/// The type argument both skills take: the item the iteration yields.
pub const ITEM: &str = "Item";

/// The methods of every skill of iteration, in declaration order.
///
/// The order is the layout of the vtable of a trait object: the construction
/// site fills the slots in this order, and the call site reads the slot of
/// the method it calls.
pub fn iteration_skills() -> Vec<(&'static str, Vec<TraitMethodSig>)> {
    vec![
        (
            ITERATOR,
            vec![TraitMethodSig {
                name: "next".to_string(),
                params: vec![(
                    "self".to_string(),
                    DataType::RefMut {
                        inner: Box::new(DataType::Unknown),
                    },
                )],
                return_type: DataType::Maybe {
                    inner: Box::new(DataType::Generic(ITEM.to_string())),
                },
            }],
        ),
        (
            ITERABLE,
            vec![TraitMethodSig {
                name: "iter".to_string(),
                params: vec![("self".to_string(), DataType::Unknown)],
                return_type: DataType::DynTrait {
                    trait_name: ITERATOR.to_string(),
                    type_args: vec![DataType::Generic(ITEM.to_string())],
                },
            }],
        ),
    ]
}
