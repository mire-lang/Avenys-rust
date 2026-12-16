//! The rules of the boundary with C.
//!
//! The type checker and the code generator have to agree on what crosses the
//! boundary: the checker refuses what has no shape in C, and the generator
//! writes the declaration of the function of C. Both read the rules from
//! here, so a type cannot be accepted by one and refused by the other.
//!
//! Three shapes cross the boundary:
//!
//! - a number, with the width C knows (`i32` is an `int`, `i64` a
//!   `long long`, `f64` a `double`);
//! - a pointer, which is the address of a managed value or a raw one;
//! - a struct of numbers, which crosses by value with the same shape on both
//!   sides.

use crate::parser::ast::DataType;
use crate::types::codegen::{llvm_type_str, render_struct_llvm_type};
use std::collections::HashMap;

/// The layout of a struct, as the program knows it.
///
/// The layout of a generic struct is the one of its declaration: the fields
/// of an instantiation are the declaration's fields with the arguments in
/// place of the parameters, and a parameter has no shape of its own.
pub fn struct_layout<'a>(
    struct_types: &'a HashMap<String, Vec<(String, DataType)>>,
    type_name: &str,
) -> Option<&'a Vec<(String, DataType)>> {
    let base = type_name.split_once('[').map(|(b, _)| b).unwrap_or(type_name);
    struct_types.get(base).or_else(|| struct_types.get(type_name))
}

/// Whether a type crosses the boundary with C.
///
/// The numbers and the pointers do. A string does not as a *value*, but it
/// crosses as a pointer: it is a managed buffer of bytes, and C sees the
/// address of that buffer, which is what the runtime has always handed over.
///
/// An array, a tuple and a `maybe` do not: they are aggregates, and their
/// layout is the program's own, which C has no way of knowing.
pub fn is_c_compatible(data_type: &DataType) -> bool {
    match data_type {
        DataType::Array { .. }
        | DataType::Maybe { .. }
        | DataType::Tuple { .. }
        | DataType::Slice { .. }
        | DataType::Closure { .. }
        | DataType::Function => false,
        _ => true,
    }
}

/// Whether a type can be a field of a struct that crosses by value.
///
/// The field has to have the same shape on both sides, and it has to have an
/// owner on the Mire side that the C side does not have to know about: a
/// number or a raw pointer, and nothing else.
pub fn is_c_field(data_type: &DataType) -> bool {
    match data_type {
        DataType::I8
        | DataType::I16
        | DataType::I32
        | DataType::I64
        | DataType::U8
        | DataType::U16
        | DataType::U32
        | DataType::U64
        | DataType::F32
        | DataType::F64
        | DataType::Bool
        | DataType::Pointer(_) => true,
        _ => false,
    }
}

/// The fields of a struct that crosses the boundary by value.
///
/// The struct crosses by value when every one of its fields is a number or a
/// raw pointer: the struct of C and the struct of Mire then have the same
/// shape. A struct with any other field crosses as a pointer instead.
pub fn by_value_fields<'a>(
    struct_types: &'a HashMap<String, Vec<(String, DataType)>>,
    type_name: &str,
) -> Option<&'a Vec<(String, DataType)>> {
    let fields = struct_layout(struct_types, type_name)?;
    if fields.iter().all(|(_, dt)| is_c_field(dt)) {
        Some(fields)
    } else {
        None
    }
}

/// The type of a parameter or a result as C sees it.
pub fn c_type_str(
    data_type: &DataType,
    struct_types: &HashMap<String, Vec<(String, DataType)>>,
) -> String {
    match data_type {
        DataType::StructNamed(name) => match by_value_fields(struct_types, name) {
            Some(fields) => render_struct_llvm_type(fields),
            None => "ptr".to_string(),
        },
        // A callback crosses as a pointer to a function of C.
        DataType::Closure { .. } | DataType::Function => "ptr".to_string(),
        other => llvm_type_str(other),
    }
}

/// The type of an argument of a callback, as C sees it.
///
/// A callback crosses as a plain function pointer, and the signature of that
/// pointer says what C calls it with. A struct crosses as a pointer even when
/// it could cross by value: the function pointer of C has no room for the
/// layout of a struct of Mire.
pub fn c_callback_type_str(data_type: &DataType) -> String {
    match data_type {
        DataType::StructNamed(_) => "ptr".to_string(),
        DataType::Closure { .. } | DataType::Function => "ptr".to_string(),
        other => llvm_type_str(other),
    }
}

/// The size of a type in bytes, as LLVM lays it out.
pub fn llvm_size_of(llvm_type: &str) -> i64 {
    match llvm_type {
        "i1" | "i8" => 1,
        "i16" => 2,
        "i32" | "float" => 4,
        "i64" | "double" | "ptr" => 8,
        "i128" => 16,
        _ => 8,
    }
}

/// The alignment of a type in bytes, as LLVM lays it out.
pub fn llvm_align_of(llvm_type: &str) -> i64 {
    llvm_size_of(llvm_type).min(8)
}

/// Rounds a value up to a multiple of its alignment.
pub fn align_up(value: i64, align: i64) -> i64 {
    if align <= 1 {
        value
    } else {
        (value + align - 1) / align * align
    }
}

/// The size of a struct in bytes, as LLVM lays it out.
///
/// The fields are laid out one after the other, each one at an offset that is
/// a multiple of its own alignment, and the struct itself is as big as its
/// alignment asks for.
pub fn aggregate_size(fields: &[(String, DataType)]) -> i64 {
    let mut offset = 0i64;
    let mut align = 1i64;
    for (_, field_type) in fields {
        let llvm_type = llvm_type_str(field_type);
        let field_align = llvm_align_of(&llvm_type);
        let field_size = llvm_size_of(&llvm_type);
        align = align.max(field_align);
        offset = align_up(offset, field_align);
        offset += field_size;
    }
    align_up(offset, align)
}
