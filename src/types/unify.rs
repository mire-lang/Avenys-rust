//! Mire's type theory: unification, coercion, promotion, ranges, and predicates.
//!
//! This module is the SOURCE OF TRUTH for type theory. The typechecker
//! (`compiler::typeck`) delegates here. Functions are `pub(crate)` and do NOT depend
//! on `TypeChecker`, so they can be tested in isolation (see `tests`).

use crate::error::{Result, type_error};
use crate::parser::ast::{DataType, Expression, Literal};

/// Resolves the resulting type of a binary operator.
///
/// Rules:
/// - Arithmetic between numerics → promoted type (see [`promote_numeric`]).
/// - `+` between `str` → `str` (concatenation).
/// - `+` between vectors → unified vector.
/// - Comparators → `bool`.
/// - Logical (`&&`, `||`) → `bool`.
/// - Bitwise / shifts → integer type of the left operand.
pub fn resolve_binary_type(operator: &str, left: &DataType, right: &DataType) -> Result<DataType> {
    match operator {
        "+" | "-" | "*" | "/" | "%" => {
            if operator == "+" && left == &DataType::Str && right == &DataType::Str {
                return Ok(DataType::Str);
            }

            if operator == "+" {
                match (left, right) {
                    (
                        DataType::Vector {
                            element_type: l_elem,
                            dynamic: l_dyn,
                        },
                        DataType::Vector {
                            element_type: r_elem,
                            dynamic: r_dyn,
                        },
                    ) => {
                        let unified_elem = unify_types(l_elem, r_elem)?;
                        return Ok(DataType::Vector {
                            element_type: Box::new(unified_elem),
                            dynamic: *l_dyn || *r_dyn,
                        });
                    }
                    (DataType::Vector { .. }, DataType::List)
                    | (DataType::List, DataType::Vector { .. })
                    | (DataType::List, DataType::List) => {
                        return Ok(DataType::Vector {
                            element_type: Box::new(DataType::Unknown),
                            dynamic: true,
                        });
                    }
                    _ => {}
                }
            }

            if is_numeric(left) && is_numeric(right) {
                return Ok(promote_numeric(left, right));
            }

            Err(type_error(
                0,
                0,
                format!(
                    "Operator '{}' not supported for {:?} and {:?}",
                    operator, left, right
                ),
            ))
        }
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            if is_comparable_pair(left, right) {
                Ok(DataType::Bool)
            } else {
                Err(type_error(
                    0,
                    0,
                    format!(
                        "Cannot compare {:?} with {:?}: comparison requires both operands to be \
                         the same kind (both numbers, both strings, both bools, or the same type)",
                        left, right
                    ),
                ))
            }
        }
        "&&" | "||" => {
            if left == &DataType::Unknown || right == &DataType::Unknown {
                return Ok(DataType::Bool);
            }
            if is_bool_like(left) && is_bool_like(right) {
                Ok(DataType::Bool)
            } else {
                Err(type_error(
                    0,
                    0,
                    format!(
                        "Logical operator '{}' requires bool operands, got {:?} and {:?}",
                        operator, left, right
                    ),
                ))
            }
        }
        "^" => {
            if left == &DataType::Unknown || right == &DataType::Unknown {
                return Ok(DataType::Unknown);
            }
            if is_bool_like(left) && is_bool_like(right) {
                Ok(DataType::Bool)
            } else if is_integer_type(left) && is_integer_type(right) {
                Ok(left.clone())
            } else {
                Err(type_error(
                    0,
                    0,
                    format!(
                        "XOR operator '^' requires either bool or integer operands, got {:?} and {:?}",
                        left, right
                    ),
                ))
            }
        }
        "&" | "|" | "<<" | ">>" => {
            if left == &DataType::Unknown || right == &DataType::Unknown {
                return Ok(DataType::Unknown);
            }
            if is_integer_type(left) && is_integer_type(right) {
                Ok(left.clone())
            } else {
                Err(type_error(
                    0,
                    0,
                    format!(
                        "Bitwise operator '{}' requires integer operands, got {:?} and {:?}",
                        operator, left, right
                    ),
                ))
            }
        }
        _ => Ok(DataType::Unknown),
    }
}

pub fn is_integer_type(ty: &DataType) -> bool {
    matches!(
        ty,
        DataType::I64
            | DataType::I32
            | DataType::I16
            | DataType::I8
            | DataType::I128
            | DataType::U64
            | DataType::U32
            | DataType::U16
            | DataType::U8
            | DataType::U128
    )
}

pub fn is_logical_operator(operator: &str) -> bool {
    matches!(operator, "&&" | "||")
}

pub fn is_match_identifier_pattern(expression: &Expression) -> bool {
    matches!(expression, Expression::Identifier(_))
}

pub fn literal_type(lit: &Literal) -> DataType {
    match lit {
        Literal::Int(_) => DataType::I64,
        Literal::Float(_) => DataType::F64,
        Literal::Char(_) => DataType::Char,
        Literal::Str(_) => DataType::Str,
        Literal::Bool(_) => DataType::Bool,
        Literal::None => DataType::None,
        Literal::List(_) => DataType::Vector {
            element_type: Box::new(DataType::Unknown),
            dynamic: false,
        },
        Literal::Dict(_) => DataType::Map {
            key_type: Box::new(DataType::Unknown),
            value_type: Box::new(DataType::Unknown),
        },
        Literal::Tuple(_) => DataType::Tuple {
            elements: Vec::new(),
        },
    }
}

/// Validates that an integer literal fits within the range of the declared type.
pub fn validate_int_literal_range(
    data_type: &DataType,
    value: i64,
    line: usize,
    column: usize,
) -> Result<()> {
    let (min, max) = match data_type {
        DataType::I8 => (-128, 127),
        DataType::I16 => (-32768, 32767),
        DataType::I32 => (-2147483648, 2147483647),
        DataType::U8 => (0, 255),
        DataType::U16 => (0, 65535),
        DataType::U32 => (0, 4294967295),
        DataType::I128 | DataType::U128 => return Ok(()),
        _ => return Ok(()),
    };
    if !(min..=max).contains(&value) {
        return Err(crate::types::errors::literal_out_of_range(
            line, column, value, data_type, min, max,
        ));
    }
    Ok(())
}

/// Unifies two types, returning the common type or an error if they are incompatible.
pub fn unify_types(left: &DataType, right: &DataType) -> Result<DataType> {
    if left == right {
        return Ok(left.clone());
    }

    if left.is_struct_like() && right.is_struct_like() {
        return match (left.struct_name(), right.struct_name()) {
            (Some(left_name), Some(right_name)) if left_name != right_name => Err(type_error(
                0,
                0,
                format!(
                    "Cannot unify incompatible struct types {:?} and {:?}",
                    left, right
                ),
            )),
            (Some(_), _) => Ok(left.clone()),
            (_, Some(_)) => Ok(right.clone()),
            _ => Ok(DataType::Struct),
        };
    }

    if left.is_enum_like() && right.is_enum_like() {
        return match (left.enum_name(), right.enum_name()) {
            (Some(left_name), Some(right_name)) if left_name != right_name => Err(type_error(
                0,
                0,
                format!(
                    "Cannot unify incompatible enum types {:?} and {:?}",
                    left, right
                ),
            )),
            (Some(_), _) => Ok(left.clone()),
            (_, Some(_)) => Ok(right.clone()),
            _ => Ok(DataType::Enum),
        };
    }

    if left == &DataType::Unknown || left == &DataType::None {
        return Ok(right.clone());
    }
    if right == &DataType::Unknown || right == &DataType::None {
        return Ok(left.clone());
    }

    if is_numeric(left) && is_numeric(right) {
        return Ok(promote_numeric(left, right));
    }

    match (left, right) {
        (
            DataType::Vector {
                element_type: left_elem,
                dynamic: left_dynamic,
            },
            DataType::Vector {
                element_type: right_elem,
                dynamic: right_dynamic,
            },
        ) => {
            let element_type = unify_types(left_elem, right_elem)?;
            return Ok(DataType::Vector {
                element_type: Box::new(element_type),
                dynamic: *left_dynamic || *right_dynamic,
            });
        }
        (
            DataType::Map {
                key_type: left_key,
                value_type: left_value,
            },
            DataType::Map {
                key_type: right_key,
                value_type: right_value,
            },
        ) => {
            let key_type = unify_types(left_key, right_key)?;
            let value_type = unify_types(left_value, right_value)?;
            return Ok(DataType::Map {
                key_type: Box::new(key_type),
                value_type: Box::new(value_type),
            });
        }
        (
            DataType::Box {
                inner: left_inner,
            },
            DataType::Box {
                inner: right_inner,
            },
        ) => {
            let inner = unify_types(left_inner, right_inner)?;
            return Ok(DataType::Box {
                inner: Box::new(inner),
            });
        }
        // Two atomic cells are the same kind of cell when they hold the same
        // kind of payload: the lock is the same, and the payload has to have
        // the same width for a read and a write to mean the same thing.
        (
            DataType::Atomic {
                inner: left_inner,
            },
            DataType::Atomic {
                inner: right_inner,
            },
        ) => {
            let inner = unify_types(left_inner, right_inner)?;
            return Ok(DataType::Atomic {
                inner: Box::new(inner),
            });
        }
        _ => {}
    }

    match (left, right) {
        (
            DataType::Result {
                ok: left_ok,
                err: left_err,
            },
            DataType::Result {
                ok: right_ok,
                err: right_err,
            },
        ) => {
            let ok = unify_types(left_ok, right_ok)?;
            let err = unify_types(left_err, right_err)?;
            return Ok(DataType::Result {
                ok: Box::new(ok),
                err: Box::new(err),
            });
        }
        (DataType::Result { ok, .. }, _) if *right == DataType::Unknown => {
            return Ok(DataType::Result {
                ok: ok.clone(),
                err: Box::new(DataType::Str),
            });
        }
        (_, DataType::Result { ok, .. }) if *left == DataType::Unknown => {
            return Ok(DataType::Result {
                ok: ok.clone(),
                err: Box::new(DataType::Str),
            });
        }
        (DataType::Maybe { inner: left_inner }, DataType::Maybe { inner: right_inner }) => {
            let inner = unify_types(left_inner, right_inner)?;
            return Ok(DataType::Maybe {
                inner: Box::new(inner),
            });
        }
        (DataType::Maybe { inner }, _) if *right == DataType::Unknown => {
            return Ok(DataType::Maybe {
                inner: inner.clone(),
            });
        }
        (_, DataType::Maybe { inner }) if *left == DataType::Unknown => {
            return Ok(DataType::Maybe {
                inner: inner.clone(),
            });
        }
        (
            DataType::Ref { inner: left_inner } | DataType::RefMut { inner: left_inner },
            DataType::Ref { inner: right_inner } | DataType::RefMut { inner: right_inner },
        ) => {
            let inner = unify_types(left_inner, right_inner)?;
            let same_kind = std::mem::discriminant(left) == std::mem::discriminant(right);
            return Ok(if same_kind {
                if matches!(left, DataType::Ref { .. }) {
                    DataType::Ref {
                        inner: Box::new(inner),
                    }
                } else {
                    DataType::RefMut {
                        inner: Box::new(inner),
                    }
                }
            } else {
                DataType::Ref {
                    inner: Box::new(inner),
                }
            });
        }
        (DataType::Ref { inner } | DataType::RefMut { inner }, other)
        | (other, DataType::Ref { inner } | DataType::RefMut { inner }) => {
            return unify_types(inner, other);
        }
        // Pointer ↔ collection coercion: a pointer returned from an FFI call
        // can be assigned to a heap-allocated collection type (they are all
        // pointers at runtime). References/strings are coerced via is_assignable
        // and by peeling &/&mut in the unifier.
        (
            DataType::Pointer(_),
            DataType::Map { .. }
            | DataType::Vector { .. }
            | DataType::Dict
            | DataType::List
            | DataType::Box { .. }
            | DataType::Atomic { .. }
            | DataType::Set
            | DataType::Enum
            | DataType::EnumNamed { .. },
        ) => Ok(right.clone()),
        (
            DataType::Map { .. }
            | DataType::Vector { .. }
            | DataType::Dict
            | DataType::List
            | DataType::Box { .. }
            | DataType::Atomic { .. }
            | DataType::Set
            | DataType::Enum
            | DataType::EnumNamed { .. },
            DataType::Pointer(_),
        ) => Ok(left.clone()),
        // A function value is a closure. The opaque `:function` type does not
        // write a signature down, so it unifies with any function value.
        (DataType::Function, DataType::Closure { .. }) | (DataType::Closure { .. }, DataType::Function) => {
            Ok(DataType::Function)
        }
        (
            DataType::Closure {
                params: left_params,
                return_type: left_return,
            },
            DataType::Closure {
                params: right_params,
                return_type: right_return,
            },
        ) => {
            if left_params.len() != right_params.len() {
                return Err(type_error(
                    0,
                    0,
                    format!(
                        "Cannot unify incompatible function types {:?} and {:?}",
                        left, right
                    ),
                ));
            }
            let mut params = Vec::with_capacity(left_params.len());
            for (left_param, right_param) in left_params.iter().zip(right_params.iter()) {
                params.push(unify_types(left_param, right_param)?);
            }
            return Ok(DataType::Closure {
                params,
                return_type: Box::new(unify_types(left_return, right_return)?),
            });
        }
        _ => {
            return Err(type_error(
                0,
                0,
                format!("Cannot unify incompatible types {:?} and {:?}", left, right),
            ));
        }
    }
}

/// Bit width of a Mire integer/float type (shared utility).
pub fn numeric_bit_width(dt: &DataType) -> Option<u32> {
    match dt {
        DataType::I8 | DataType::U8 => Some(8),
        DataType::I16 | DataType::U16 => Some(16),
        DataType::I32 | DataType::U32 => Some(32),
        DataType::I64 | DataType::U64 => Some(64),
        DataType::I128 | DataType::U128 => Some(128),
        DataType::F32 => Some(32),
        DataType::F64 => Some(64),
        DataType::Char => Some(32),
        _ => None,
    }
}

/// Promotes two numeric types to the common wider type (without loss).
///
/// Rules:
/// - If either is `f64`, the result is `f64`.
/// - If either is `f32` (and neither is `f64`), the result is `f32`.
/// - If both are integers, the result is the integer with greater width/range.
///
/// This function is ONLY used when promotion does not lose information (e.g. in
/// arithmetic operators). Assignment with precision loss is a separate error
/// (see `is_assignable`).
pub fn promote_numeric(left: &DataType, right: &DataType) -> DataType {
    use DataType::*;
    let is_float = |t: &DataType| matches!(t, F32 | F64);
    if is_float(left) || is_float(right) {
        if *left == F64 || *right == F64 {
            return F64;
        }
        return F32;
    }
    let rank = |t: &DataType| -> u32 {
        match t {
            I128 => 11,
            U128 => 10,
            I64 => 9,
            U64 => 8,
            I32 => 7,
            U32 => 6,
            I16 => 5,
            U16 => 4,
            I8 => 3,
            U8 => 2,
            Char => 3,
            _ => 0,
        }
    };
    if rank(left) >= rank(right) {
        left.clone()
    } else {
        right.clone()
    }
}

pub fn is_numeric(dtype: &DataType) -> bool {
    matches!(
        dtype,
        DataType::I8
            | DataType::I16
            | DataType::I32
            | DataType::I64
            | DataType::I128
            | DataType::U8
            | DataType::U16
            | DataType::U32
            | DataType::U64
            | DataType::U128
            | DataType::F32
            | DataType::F64
    )
}

pub fn is_bool_like(dtype: &DataType) -> bool {
    matches!(
        dtype,
        DataType::Bool | DataType::Anything | DataType::Unknown
    )
}

/// Broad "is this a runtime container/reference class" test, used to decide
/// whether two operands belong to the same comparison class.
fn is_reference_class(dtype: &DataType) -> bool {
    matches!(
        dtype,
        DataType::List
            | DataType::Vector { .. }
            | DataType::Dict
            | DataType::Map { .. }
            | DataType::Tuple { .. }
            | DataType::Set
            | DataType::Box { .. }
            | DataType::Datetime
            | DataType::Result { .. }
            | DataType::Maybe { .. }
            | DataType::DynTrait { .. }
            | DataType::Array { .. }
            | DataType::Slice { .. }
            | DataType::Ref { .. }
            | DataType::RefMut { .. }
            | DataType::Function
            | DataType::Closure { .. }
    )
}

/// Are `left` and `right` mutually comparable with `==` / `!=` / `<` / …?
///
/// Without this check the typechecker accepted `i64 == str`, which reached
/// codegen as an `inttoptr` + `strcmp` and dereferenced a small integer as a
/// string pointer (SIGSEGV). The rule is "same class", not "identical type",
/// so `str == str`, `i64 == f64` and `S == S` all stay legal.
///
/// `Unknown` / `Anything` are inference placeholders, so they defer the decision.
/// `None` is the *void* marker of statement-only builtins (`dasu`, `fs::write`,
/// `map::remove`, …) — it carries no value, so comparing one is always a bug.
/// Strips borrow wrappers for a comparison check.
///
/// Borrow-vs-value is not a meaningful distinction when comparing: `&str == ""`
/// and `"" == &str` compare the pointee, exactly as `unify_types` already
/// assumes when it unifies `Ref{inner}` against a bare `inner` (see the
/// `Ref { inner } | RefMut { inner }, other` arm above). Keeping the comparison
/// rule consistent with unification is what lets existing code such as
/// `if path == ""` on a `path :&str` parameter keep compiling.
fn strip_borrow(dt: &DataType) -> &DataType {
    match dt {
        DataType::Ref { inner } | DataType::RefMut { inner } => strip_borrow(inner),
        other => other,
    }
}

pub fn is_comparable_pair(left: &DataType, right: &DataType) -> bool {
    if matches!(left, DataType::Unknown | DataType::Anything)
        || matches!(right, DataType::Unknown | DataType::Anything)
    {
        return true;
    }
    if matches!(left, DataType::None) || matches!(right, DataType::None) {
        return false;
    }
    if is_numeric(left) && is_numeric(right) {
        return true;
    }
    if is_bool_like(left) && is_bool_like(right) {
        return true;
    }
    if left == right {
        return true;
    }
    // A pointer returned from an FFI call (e.g. result::unwrap::str::or) can be
    // compared against a string literal; both are pointers to bytes at runtime.
    if (matches!(left, DataType::Pointer(_)) && matches!(right, DataType::Str))
        || (matches!(right, DataType::Pointer(_)) && matches!(left, DataType::Str))
    {
        return true;
    }
    // A pointer against an integer is the null check, which is how every
    // allocator return is tested. Without this the comparison is rejected, and
    // the only way to test for failure becomes comparing against a pointer
    // literal that the language does not have.
    if (matches!(left, DataType::Pointer(_)) && is_numeric(right))
        || (matches!(right, DataType::Pointer(_)) && is_numeric(left))
    {
        return true;
    }
    // Borrow-vs-value: compare the pointees. Only identical underlying types
    // become comparable, so this widens `&str`/`&i64` against their own value
    // type without making unrelated types comparable.
    let l = strip_borrow(left);
    let r = strip_borrow(right);
    if l != left || r != right {
        if l == r {
            return true;
        }
        if is_numeric(l) && is_numeric(r) {
            return true;
        }
        if is_bool_like(l) && is_bool_like(r) {
            return true;
        }
    }
    if left.is_struct_like() && right.is_struct_like() {
        return left.struct_name() == right.struct_name();
    }
    if matches!(left, DataType::Enum | DataType::EnumNamed(_))
        && matches!(right, DataType::Enum | DataType::EnumNamed(_))
    {
        return true;
    }
    if is_reference_class(left) && is_reference_class(right) {
        return true;
    }
    if matches!(left, DataType::Generic(_)) || matches!(right, DataType::Generic(_)) {
        return true;
    }
    false
}

/// Is the assignment of `actual` to `expected` valid?
///
/// Precision rules (Phase 0): an assignment between numeric types of different
/// width/sign is valid ONLY if there is no information loss (the target type is
/// wider or equal in range). If there is loss (e.g. `i64` -> `i8`, `f64` -> `f32`,
/// `i32` -> `u8`), an explicit type ascription/conversion is required; otherwise
/// it is a typecheck error (not a silent widening).
pub fn is_assignable(expected: &DataType, actual: &DataType) -> bool {
    if matches!(expected, DataType::Generic(_)) || matches!(actual, DataType::Generic(_)) {
        return true;
    }
    if expected == actual {
        return true;
    }

    if expected.is_struct_like() && actual.is_struct_like() {
        return match (expected.struct_name(), actual.struct_name()) {
            (Some(expected_name), Some(actual_name)) => expected_name == actual_name,
            _ => true,
        };
    }

    if expected.is_enum_like() && actual.is_enum_like() {
        return match (expected.enum_name(), actual.enum_name()) {
            (Some(expected_name), Some(actual_name)) => expected_name == actual_name,
            _ => true,
        };
    }

    match (expected, actual) {
        (
            DataType::Ref {
                inner: expected_inner,
            },
            DataType::Ref {
                inner: actual_inner,
            }
            | DataType::RefMut {
                inner: actual_inner,
            },
        ) => {
            return is_assignable(expected_inner, actual_inner);
        }
        (
            DataType::RefMut {
                inner: expected_inner,
            },
            DataType::RefMut {
                inner: actual_inner,
            },
        ) => {
            return is_assignable(expected_inner, actual_inner);
        }
        (
            DataType::Box {
                inner: expected_inner,
            },
            DataType::Box {
                inner: actual_inner,
            },
        ) => {
            return is_assignable(expected_inner, actual_inner);
        }
        (
            DataType::Atomic {
                inner: expected_inner,
            },
            DataType::Atomic {
                inner: actual_inner,
            },
        ) => {
            return is_assignable(expected_inner, actual_inner);
        }
        (DataType::RefMut { .. }, DataType::Ref { .. }) => return false,
        (DataType::Ref { inner, .. } | DataType::RefMut { inner, .. }, _) => {
            return is_assignable(inner, actual);
        }
        _ => {}
    }

    if expected == &DataType::None {
        return true;
    }
    if expected == &DataType::Anything || actual == &DataType::Unknown {
        return true;
    }

    if expected == &DataType::Unknown {
        return true;
    }

    // FFI coercion: Ref/RefMut/Str and heap-allocated collection types can be
    // passed where Pointer is expected (they are all pointers at runtime).
    if matches!(expected, DataType::Pointer(_)) {
        return matches!(
            actual,
            DataType::Ref { .. }
                | DataType::RefMut { .. }
                | DataType::Str
                | DataType::Map { .. }
                | DataType::Vector { .. }
                | DataType::Dict
                | DataType::List
                | DataType::Box { .. }
                | DataType::Atomic { .. }
                | DataType::Set
                | DataType::Enum
                | DataType::EnumNamed { .. }
        );
    }

    // Reverse FFI coercion: a Pointer returned from an FFI call can be assigned
    // back to a reference or heap-allocated collection type (they are all
    // pointers at runtime). The `Ref`/`RefMut`/`Str` cases let a `ptr` parameter
    // forward a raw pointer to an extern declared with `&mut str` (mire's
    // aux/pal `random_fill`).
    if matches!(actual, DataType::Pointer(_)) {
        return matches!(
            expected,
            DataType::Ref { .. }
                | DataType::RefMut { .. }
                | DataType::Str
                | DataType::Map { .. }
                | DataType::Vector { .. }
                | DataType::Dict
                | DataType::List
                | DataType::Box { .. }
                | DataType::Atomic { .. }
                | DataType::Set
                | DataType::Enum
                | DataType::EnumNamed { .. }
        );
    }

    if expected == &DataType::Dict && actual == &DataType::List {
        return true;
    }

    if matches!(expected, DataType::Map { .. }) && actual == &DataType::Dict {
        return true;
    }

    match (expected, actual) {
        (
            DataType::Result {
                ok: expected_ok,
                err: expected_err,
            },
            DataType::Result {
                ok: actual_ok,
                err: actual_err,
            },
        ) => {
            return is_assignable(expected_ok, actual_ok)
                && is_assignable(expected_err, actual_err);
        }
        (
            DataType::Maybe {
                inner: expected_inner,
            },
            DataType::Maybe {
                inner: actual_inner,
            },
        ) => {
            return is_assignable(expected_inner, actual_inner);
        }
        (
            DataType::Array {
                element_type: expected_elem,
                ..
            }
            | DataType::Slice {
                element_type: expected_elem,
            },
            DataType::Vector {
                element_type: actual_elem,
                ..
            },
        ) => {
            return is_assignable(expected_elem, actual_elem);
        }
        (DataType::Array { .. } | DataType::Slice { .. }, DataType::List) => return true,
        (
            DataType::Vector {
                element_type: expected_elem,
                ..
            },
            DataType::Vector {
                element_type: actual_elem,
                ..
            },
        ) => {
            return is_assignable(expected_elem, actual_elem);
        }
        (DataType::Vector { .. }, DataType::List) => return true,
        _ => {}
    }

    // A function value is a closure: a code pointer together with the
    // environment it captured. Two closure types match when their parameters
    // and their return type match. The parameters have to match exactly: the
    // caller hands the arguments over as the expected type writes them, so a
    // narrower parameter would read them wrong. The opaque `:function` type
    // accepts any function value, because its signature is not written down.
    match (expected, actual) {
        (
            DataType::Closure {
                params: expected_params,
                return_type: expected_return,
            },
            DataType::Closure {
                params: actual_params,
                return_type: actual_return,
            },
        ) => {
            return expected_params.len() == actual_params.len()
                && expected_params
                    .iter()
                    .zip(actual_params.iter())
                    .all(|(expected, actual)| expected == actual)
                && is_assignable(expected_return, actual_return);
        }
        (DataType::Function, DataType::Closure { .. } | DataType::Function) => return true,
        (DataType::Closure { .. }, DataType::Function) => return true,
        _ => {}
    }

    // Numeric assignment: only valid without precision loss.
    if is_numeric(expected) && is_numeric(actual) {
        return numeric_bit_width(expected) >= numeric_bit_width(actual)
            && float_to_int_preserves_sign(expected, actual);
    }

    false
}

/// Checks that assigning does not cross the signed/unsigned boundary in a lossy
/// manner (e.g. `u64` -> `i64` is valid by width, but `u64` -> `i32` is not).
fn float_to_int_preserves_sign(expected: &DataType, actual: &DataType) -> bool {
    use DataType::*;
    let is_signed = |t: &DataType| matches!(t, I8 | I16 | I32 | I64 | I128 | F32 | F64 | Char);
    let is_unsigned = |t: &DataType| matches!(t, U8 | U16 | U32 | U64 | U128);
    match (expected, actual) {
        // float -> int always requires explicit conversion (fractional loss).
        (I8 | I16 | I32 | I64 | I128 | U8 | U16 | U32 | U64 | U128, F32 | F64) => false,
        // int -> float is only safe if the float is wider (f64 covers i64/u64).
        (F32 | F64, I8 | I16 | I32 | I64 | I128 | U8 | U16 | U32 | U64 | U128) => {
            numeric_bit_width(expected) >= numeric_bit_width(actual)
        }
        // signed -> unsigned of same width: valid (bitwise representation is the same).
        (e, a)
            if is_unsigned(e) && is_signed(a) && numeric_bit_width(e) == numeric_bit_width(a) =>
        {
            true
        }
        // unsigned -> signed of same width: valid by width.
        (e, a)
            if is_signed(e) && is_unsigned(a) && numeric_bit_width(e) == numeric_bit_width(a) =>
        {
            true
        }
        _ => true,
    }
}
