use crate::parser::ast::{DataType, Expression};
pub(crate) use crate::types::codegen::{llvm_elem_type_str, llvm_type_byte_size};
use std::collections::{HashMap, HashSet};

pub(crate) fn extract_data_type(expr: &Expression) -> DataType {
    expr.data_type()
}

pub(crate) fn is_map_or_dict_type(dt: &DataType) -> bool {
    matches!(dt, DataType::Map { .. } | DataType::Dict)
}

pub(crate) fn is_pointer_valued_type(dt: &DataType) -> bool {
    matches!(
        dt,
        DataType::Str
            | DataType::List
            | DataType::Vector { .. }
            | DataType::Dict
            | DataType::Map { .. }
            | DataType::Struct
            | DataType::StructNamed(_)
            | DataType::Ref { .. }
            | DataType::RefMut { .. }
            | DataType::Box { .. }
            | DataType::Atomic { .. }
            | DataType::Tuple { .. }
            | DataType::Set
            | DataType::Datetime
            | DataType::DynTrait { .. }
            | DataType::Result { .. }
            | DataType::Maybe { .. }
            | DataType::Anything
            | DataType::Unknown
    )
}

pub(crate) fn is_trivial_deref(source: &DataType, target: &DataType) -> bool {
    if !matches!(source, DataType::Ref { .. } | DataType::RefMut { .. }) {
        return false;
    }
    matches!(
        target,
        DataType::Str
            | DataType::List
            | DataType::Vector { .. }
            | DataType::Dict
            | DataType::Map { .. }
            | DataType::Box { .. }
            | DataType::Atomic { .. }
            | DataType::Struct
            | DataType::StructNamed(_)
            | DataType::Function
            | DataType::Tuple { .. }
            | DataType::Set
            | DataType::Datetime
            | DataType::Slice { .. }
            | DataType::DynTrait { .. }
            | DataType::Result { .. }
            | DataType::Maybe { .. }
    )
}

pub(crate) fn data_type_to_kind(dt: &DataType) -> i64 {
    match dt {
        DataType::Bool => 2,
        DataType::Str => 3,
        DataType::Map { .. } | DataType::Dict => 4,
        DataType::Vector { .. }
        | DataType::List
        | DataType::Array { .. }
        | DataType::Struct
        | DataType::StructNamed(_)
        | DataType::Ref { .. }
        | DataType::RefMut { .. }
        | DataType::Box { .. }
        | DataType::Atomic { .. } => 5,
        _ => 1,
    }
}

/// The type a pointer expression points at, when it carries one.
///
/// A dereference of a bare `:ptr` has no pointee type, so this returns `None`
/// and the caller falls back to the pointer's own type. An extern declared to
/// return `&u32` does carry one, which is what lets `*p = v` store the right
/// width.
pub(crate) fn pointee_referenced_type(ty: &DataType) -> Option<DataType> {
    match ty {
        DataType::Ref { inner } | DataType::RefMut { inner } => Some((**inner).clone()),
        DataType::Box { inner } => Some((**inner).clone()),
        _ => None,
    }
}

/// Byte size of a value laid out by this program.
///
/// `box[T]` allocates `sizeof(T)`, so the lowering needs a real size for
/// aggregates too, not just scalars. Fields are aligned to their natural width
/// and the struct is rounded up to its widest field, matching the layout LLVM
/// derives for the same field list. A recursive type can only recurse through a
/// `box`, which is pointer-sized, so the walk terminates.
pub(crate) fn size_of_type(dt: &DataType, structs: &HashMap<String, Vec<(String, DataType)>>) -> i64 {
    size_of_type_inner(dt, structs, &mut HashSet::new())
}

fn align_up(value: i64, align: i64) -> i64 {
    if align <= 1 {
        value
    } else {
        (value + align - 1) / align * align
    }
}

fn size_of_type_inner(
    dt: &DataType,
    structs: &HashMap<String, Vec<(String, DataType)>>,
    seen: &mut HashSet<String>,
) -> i64 {
    match dt {
        DataType::I8 | DataType::U8 | DataType::Bool => 1,
        DataType::I16 | DataType::U16 => 2,
        DataType::I32 | DataType::U32 | DataType::F32 | DataType::Char => 4,
        DataType::I64 | DataType::U64 | DataType::F64 => 8,
        DataType::I128 | DataType::U128 => 16,
        DataType::Array { element_type, size } => {
            size_of_type_inner(element_type, structs, seen) * (*size as i64)
        }
        DataType::Box { .. }
        | DataType::Atomic { .. }
        | DataType::Ref { .. }
        | DataType::RefMut { .. }
        | DataType::Pointer(_)
        | DataType::Str
        | DataType::List
        | DataType::Vector { .. }
        | DataType::Dict
        | DataType::Map { .. }
        | DataType::Set
        | DataType::Datetime
        | DataType::DynTrait { .. }
        | DataType::Enum
        | DataType::EnumNamed(_)
        | DataType::Generic(_)
        | DataType::Result { .. }
        | DataType::Slice { .. } => 8,
        // A tuple is a literal struct. Its fields are laid out like the fields
        // of a struct: each at its natural alignment, the whole rounded up to
        // the widest field.
        DataType::Tuple { elements } => {
            let mut offset = 0;
            let mut max_align = 1;
            for element in elements {
                let element_size = size_of_type_inner(element, structs, seen);
                let element_align = element_size.clamp(1, 8);
                offset = align_up(offset, element_align);
                offset += element_size;
                max_align = max_align.max(element_align);
            }
            align_up(offset, max_align)
        }
        // A function value is a `{ code pointer, environment pointer }` pair,
        // the same shape a closure has.
        DataType::Function | DataType::Closure { .. } => 16,
        DataType::Maybe { inner } => {
            // `{ i1, T }` with padding to the payload's alignment.
            let payload = size_of_type_inner(inner, structs, seen);
            let align = payload.clamp(1, 8);
            align_up(1, align) + payload
        }
        DataType::StructNamed(name) => {
            let canonical = crate::types::generics::canonical_instantiation_name(name);
            let Some(fields) = structs.get(name).or_else(|| structs.get(&canonical)) else {
                return 8;
            };
            if !seen.insert(name.clone()) {
                return 8;
            }
            let mut offset = 0;
            let mut max_align = 1;
            for (_, field) in fields {
                let field_size = size_of_type_inner(field, structs, seen);
                let field_align = field_size.clamp(1, 8);
                offset = align_up(offset, field_align);
                offset += field_size;
                max_align = max_align.max(field_align);
            }
            seen.remove(name);
            align_up(offset, max_align).max(1)
        }
        DataType::Struct => 8,
        DataType::Db => 8,
        DataType::None => 0,
        DataType::Unknown | DataType::Anything => 8,
    }
}
