//! The type arguments of a skill.
//!
//! A skill may take type arguments: `skill Iterable[Item]`. The declaration
//! of the methods talks about the arguments as placeholders (`DataType::Generic`),
//! and an implementation binds them to the types it uses: an implementation of
//! `Iterator` whose `next` answers `maybe[i64]` says that its `Item` is `i64`.
//!
//! The binding is read out of the implementation, so the program does not
//! repeat the argument it already wrote in the signature of the method.

use std::collections::HashMap;

use crate::parser::ast::DataType;

/// Reads the binding of the type arguments of a skill out of a pair of types.
///
/// `required` is the type the skill declares (with the placeholders of its
/// type arguments) and `implemented` is the type the implementation uses. A
/// placeholder takes the type it stands for, and the walk continues into the
/// types that carry it.
pub(super) fn infer_binding(
    required: &DataType,
    implemented: &DataType,
    bindings: &mut HashMap<String, DataType>,
) {
    match (required, implemented) {
        (DataType::Generic(name), other) => {
            // The first binding wins: a skill that uses the same argument in
            // two places has to mean the same type in both.
            bindings
                .entry(name.clone())
                .or_insert_with(|| other.clone());
        }
        (DataType::Maybe { inner: req }, DataType::Maybe { inner: imp }) => {
            infer_binding(req, imp, bindings);
        }
        (
            DataType::DynTrait {
                trait_name: req_skill,
                type_args: req_args,
            },
            DataType::DynTrait {
                trait_name: imp_skill,
                type_args: imp_args,
            },
        ) => {
            if req_skill == imp_skill {
                for (req, imp) in req_args.iter().zip(imp_args.iter()) {
                    infer_binding(req, imp, bindings);
                }
            }
        }
        (DataType::Ref { inner: req }, DataType::Ref { inner: imp }) => {
            infer_binding(req, imp, bindings);
        }
        (DataType::RefMut { inner: req }, DataType::RefMut { inner: imp }) => {
            infer_binding(req, imp, bindings);
        }
        (DataType::Box { inner: req }, DataType::Box { inner: imp }) => {
            infer_binding(req, imp, bindings);
        }
        (
            DataType::Vector {
                element_type: req, ..
            },
            DataType::Vector {
                element_type: imp, ..
            },
        ) => infer_binding(req, imp, bindings),
        (
            DataType::Array {
                element_type: req, ..
            },
            DataType::Array {
                element_type: imp, ..
            },
        ) => infer_binding(req, imp, bindings),
        _ => {}
    }
}

/// Replaces the placeholders of the type arguments of a skill with the types
/// they were bound to.
pub(super) fn substitute(dt: &DataType, bindings: &HashMap<String, DataType>) -> DataType {
    match dt {
        DataType::Generic(name) => bindings
            .get(name)
            .cloned()
            .unwrap_or_else(|| dt.clone()),
        DataType::Maybe { inner } => DataType::Maybe {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::DynTrait {
            trait_name,
            type_args,
        } => DataType::DynTrait {
            trait_name: trait_name.clone(),
            type_args: type_args
                .iter()
                .map(|arg| substitute(arg, bindings))
                .collect(),
        },
        DataType::Ref { inner } => DataType::Ref {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::RefMut { inner } => DataType::RefMut {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Box { inner } => DataType::Box {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Vector {
            element_type,
            dynamic,
        } => DataType::Vector {
            element_type: Box::new(substitute(element_type, bindings)),
            dynamic: *dynamic,
        },
        DataType::Array {
            element_type,
            size,
        } => DataType::Array {
            element_type: Box::new(substitute(element_type, bindings)),
            size: *size,
        },
        DataType::Result { ok, err } => DataType::Result {
            ok: Box::new(substitute(ok, bindings)),
            err: Box::new(substitute(err, bindings)),
        },
        _ => dt.clone(),
    }
}
