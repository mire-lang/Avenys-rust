//! Concrete instantiation of generic aggregate types.
//!
//! A generic type parameter has no layout of its own: the layout of a payload
//! depends on the type argument the declaration was instantiated with. Codegen
//! therefore needs every concrete instantiation the program uses
//! (`Box[i64]`, `Box[str]`, `Opt[str]`, ...) as a type in its own right.
//!
//! This module finds those instantiations in the analysed AST and substitutes
//! the type parameters into the declaration's fields. The MIR lowering and the
//! constructor emitter both consume the result, so the tagged struct a value is
//! built with and the one its payload is read from have the same layout.

use crate::parser::ast::{DataType, Expression, Program, Statement};
use std::collections::HashMap;

/// One concrete use of a generic type, e.g. `Box[i64]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeInstantiation {
    /// The full instantiated name, `Box[i64]`.
    pub name: String,
    /// The parsed type arguments, `[i64]`.
    pub args: Vec<DataType>,
}

/// The concrete instantiations of generic structs and enums in a program.
#[derive(Debug, Clone, Default)]
pub struct GenericInstantiations {
    /// Keyed by the declaration's base name (`Box`).
    pub structs: HashMap<String, Vec<TypeInstantiation>>,
    /// Keyed by the declaration's base name (`Opt`).
    pub enums: HashMap<String, Vec<TypeInstantiation>>,
}

impl GenericInstantiations {
    fn record(table: &mut HashMap<String, Vec<TypeInstantiation>>, full_name: &str) {
        let canonical = canonical_instantiation_name(full_name);
        let (base, args) = split_nominal(&canonical);
        // A parameter that is still generic has no concrete layout to build.
        if args.is_empty()
            || args
                .iter()
                .any(|arg| matches!(arg, DataType::Generic(_) | DataType::Unknown))
        {
            return;
        }
        let entry = table.entry(base).or_default();
        if !entry.iter().any(|item| item.name == canonical) {
            entry.push(TypeInstantiation {
                name: canonical,
                args,
            });
        }
    }

    fn record_struct(&mut self, name: &str) {
        Self::record(&mut self.structs, name);
    }

    fn record_enum(&mut self, name: &str) {
        Self::record(&mut self.enums, name);
    }
}

/// Splits `Box[i64]` into `Box` and `[i64]`.
///
/// Arguments are separated by commas or whitespace at bracket depth zero, which
/// accepts both the space-joined spelling the AST stores and the comma-separated
/// spelling a person writes in an annotation.
pub fn split_nominal(name: &str) -> (String, Vec<DataType>) {
    let trimmed = name.trim();
    if let Some(start) = trimmed.find('[')
        && trimmed.ends_with(']')
    {
        let base = trimmed[..start].trim().to_string();
        let inner = &trimmed[start + 1..trimmed.len() - 1];
        return (base, parse_type_args(inner));
    }
    (trimmed.to_string(), Vec::new())
}

fn parse_type_args(inner: &str) -> Vec<DataType> {
    let mut args = Vec::new();
    let mut depth: i32 = 0;
    let mut start = 0usize;
    for (idx, ch) in inner.char_indices() {
        let is_separator = (ch == ',' || ch.is_whitespace()) && depth == 0;
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if is_separator => {
                let part = inner[start..idx].trim();
                if !part.is_empty() {
                    args.push(parse_type_arg(part));
                }
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        args.push(parse_type_arg(tail));
    }
    args
}

fn parse_type_arg(part: &str) -> DataType {
    let parsed = DataType::parse_type(part);
    if parsed != DataType::Unknown {
        return parsed;
    }
    // Some names arrive as the debug spelling of a scalar (`I64`, `Str`), which
    // the type checker uses when it composes an instantiated type name.
    let lowered = part.to_ascii_lowercase();
    if lowered == "none" {
        return DataType::None;
    }
    let parsed = DataType::parse_type(&lowered);
    if parsed != DataType::Unknown {
        return parsed;
    }
    DataType::Generic(part.to_string())
}

/// Substitutes the type parameters of a declaration with the arguments of one
/// instantiation.
pub fn substitute(data_type: &DataType, bindings: &HashMap<String, DataType>) -> DataType {
    match data_type {
        DataType::Generic(name) => bindings.get(name).cloned().unwrap_or(DataType::Unknown),
        DataType::Vector {
            element_type,
            dynamic,
        } => DataType::Vector {
            element_type: Box::new(substitute(element_type, bindings)),
            dynamic: *dynamic,
        },
        DataType::Map {
            key_type,
            value_type,
        } => DataType::Map {
            key_type: Box::new(substitute(key_type, bindings)),
            value_type: Box::new(substitute(value_type, bindings)),
        },
        DataType::Array { element_type, size } => DataType::Array {
            element_type: Box::new(substitute(element_type, bindings)),
            size: *size,
        },
        DataType::Slice { element_type } => DataType::Slice {
            element_type: Box::new(substitute(element_type, bindings)),
        },
        DataType::Ref { inner } => DataType::Ref {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::RefMut { inner } => DataType::RefMut {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Pointer(inner) => DataType::Pointer(Box::new(substitute(inner, bindings))),
        DataType::Result { ok, err } => DataType::Result {
            ok: Box::new(substitute(ok, bindings)),
            err: Box::new(substitute(err, bindings)),
        },
        DataType::Maybe { inner } => DataType::Maybe {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Box { inner } => DataType::Box {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Atomic { inner } => DataType::Atomic {
            inner: Box::new(substitute(inner, bindings)),
        },
        DataType::Closure {
            params,
            return_type,
        } => DataType::Closure {
            params: params.iter().map(|p| substitute(p, bindings)).collect(),
            return_type: Box::new(substitute(return_type, bindings)),
        },
        other => other.clone(),
    }
}

/// Pairs a declaration's type parameters with one instantiation's arguments.
pub fn bindings_for(type_params: &[String], args: &[DataType]) -> HashMap<String, DataType> {
    type_params
        .iter()
        .cloned()
        .zip(args.iter().cloned())
        .collect()
}

/// The spelling used for a type argument inside an instantiated name.
///
/// It is the spelling the language uses in annotations (`i64`, `str`, `bool`),
/// not the debug spelling of the enum variant, so an inferred instantiation and
/// a written one name the same concrete type.
pub fn data_type_arg_name(data_type: &DataType) -> String {
    match data_type {
        DataType::I8 => "i8".to_string(),
        DataType::I16 => "i16".to_string(),
        DataType::I32 => "i32".to_string(),
        DataType::I64 => "i64".to_string(),
        DataType::I128 => "i128".to_string(),
        DataType::U8 => "u8".to_string(),
        DataType::U16 => "u16".to_string(),
        DataType::U32 => "u32".to_string(),
        DataType::U64 => "u64".to_string(),
        DataType::U128 => "u128".to_string(),
        DataType::F32 => "f32".to_string(),
        DataType::F64 => "f64".to_string(),
        DataType::Char => "char".to_string(),
        DataType::Str => "str".to_string(),
        DataType::Bool => "bool".to_string(),
        DataType::None => "none".to_string(),
        DataType::StructNamed(name) | DataType::EnumNamed(name) => name.clone(),
        DataType::Generic(name) => name.clone(),
        DataType::Vector { element_type, .. } => {
            format!("vec[{}]", data_type_arg_name(element_type))
        }
        DataType::Map {
            key_type,
            value_type,
        } => format!(
            "map[{} {}]",
            data_type_arg_name(key_type),
            data_type_arg_name(value_type)
        ),
        DataType::Array { element_type, size } => {
            format!("arr[{} {}]", data_type_arg_name(element_type), size)
        }
        DataType::Slice { element_type } => {
            format!("slice[{}]", data_type_arg_name(element_type))
        }
        DataType::Ref { inner } => format!("&{}", data_type_arg_name(inner)),
        DataType::RefMut { inner } => format!("&mut {}", data_type_arg_name(inner)),
        DataType::Pointer(inner) => format!("*{}", data_type_arg_name(inner)),
        DataType::Maybe { inner } => format!("maybe[{}]", data_type_arg_name(inner)),
        DataType::Box { inner } => format!("box[{}]", data_type_arg_name(inner)),
        DataType::Atomic { inner } => format!("atomic[{}]", data_type_arg_name(inner)),
        DataType::Result { ok, err } => format!(
            "result[{} {}]",
            data_type_arg_name(ok),
            data_type_arg_name(err)
        ),
        other => format!("{other:?}"),
    }
}

/// Builds the canonical name of an instantiation, `Box[i64]`.
pub fn instantiation_name(base: &str, args: &[DataType]) -> String {
    if args.is_empty() {
        return base.to_string();
    }
    format!(
        "{}[{}]",
        base,
        args.iter()
            .map(data_type_arg_name)
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// Rewrites an instantiated name to the canonical spelling of its arguments.
///
/// Both `Opt[I64]` (the form the type checker composes) and `Opt[i64]` (the form
/// written by a person) name the same instantiation, so they have to share a
/// key, a constructor and a layout.
pub fn canonical_instantiation_name(name: &str) -> String {
    let (base, args) = split_nominal(name);
    instantiation_name(&base, &args)
}

/// Turns an instantiated aggregate name into an LLVM symbol fragment.
///
/// LLVM identifiers may contain letters, digits, `_`, `.` and `$`, but not the
/// brackets of `Opt[i64]`. Only the bracketed part is rewritten, so a
/// non-generic `State.Done` keeps its existing symbol.
pub fn sanitize_aggregate_symbol(name: &str) -> String {
    if !name.contains('[') {
        return name.to_string();
    }
    name.chars()
        .map(|c| match c {
            '[' => '_',
            ']' => '_',
            c if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$' => c,
            _ => '_',
        })
        .collect()
}

/// Collects every concrete instantiation of a generic struct or enum.
pub fn collect_instantiations(program: &Program) -> GenericInstantiations {
    let mut instantiations = GenericInstantiations::default();
    for statement in &program.statements {
        scan_statement(statement, &mut instantiations);
    }
    instantiations
}

fn scan_statement(statement: &Statement, instantiations: &mut GenericInstantiations) {
    match statement {
        Statement::Let {
            data_type, value, ..
        } => {
            scan_type(data_type, instantiations);
            if let Some(value) = value {
                scan_expression(value, instantiations);
            }
        }
        Statement::LetTuple { value, .. } => scan_expression(value, instantiations),
        Statement::Assignment { value, .. } => scan_expression(value, instantiations),
        Statement::Function {
            params,
            body,
            return_type,
            ..
        } => {
            for (_, param_type) in params {
                scan_type(param_type, instantiations);
            }
            scan_type(return_type, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Statement::Return(Some(expression)) => scan_expression(expression, instantiations),
        Statement::If {
            condition,
            then_branch,
            else_branch,
        } => {
            scan_expression(condition, instantiations);
            for statement in then_branch {
                scan_statement(statement, instantiations);
            }
            if let Some(else_branch) = else_branch {
                for statement in else_branch {
                    scan_statement(statement, instantiations);
                }
            }
        }
        Statement::While { condition, body } => {
            scan_expression(condition, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Statement::For { iterable, body, .. } => {
            scan_expression(iterable, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Statement::Find { iterable, body, .. } => {
            scan_expression(iterable, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Statement::Expression(expression) => scan_expression(expression, instantiations),
        Statement::Match {
            value,
            cases,
            default,
        } => {
            scan_expression(value, instantiations);
            for (pattern, body) in cases {
                scan_expression(pattern, instantiations);
                for statement in body {
                    scan_statement(statement, instantiations);
                }
            }
            for statement in default {
                scan_statement(statement, instantiations);
            }
        }
        Statement::Type { fields, .. } => {
            for field in fields {
                scan_statement(field, instantiations);
            }
        }
        Statement::Impl { methods, .. } => {
            for method in methods {
                scan_statement(method, instantiations);
            }
        }
        Statement::ExternFunction {
            params,
            return_type,
            ..
        } => {
            for (_, param_type) in params {
                scan_type(param_type, instantiations);
            }
            scan_type(return_type, instantiations);
        }
        Statement::Unsafe { body, .. } => {
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Statement::Asm { instructions } => {
            for (_, expression) in instructions {
                scan_expression(expression, instantiations);
            }
        }
        Statement::Drop { value } => scan_expression(value, instantiations),
        Statement::New {
            value,
            declared_type,
        } => {
            scan_type(declared_type, instantiations);
            if let Some(value) = value {
                scan_expression(value, instantiations);
            }
        }
        Statement::Own { value, inner_type } => {
            scan_type(inner_type, instantiations);
            if let Some(value) = value {
                scan_expression(value, instantiations);
            }
        }
        Statement::Move { value, .. } => scan_expression(value, instantiations),
        Statement::Enum { variants, .. } => {
            for variant in variants {
                for payload_type in &variant.data_types {
                    scan_type(payload_type, instantiations);
                }
            }
        }
        Statement::Query { ops, .. } => {
            for op in ops {
                scan_query_op(op, instantiations);
            }
        }
        Statement::Skill { .. }
        | Statement::Break
        | Statement::Continue
        | Statement::ExternLib { .. }
        | Statement::Load { .. }
        | Statement::LoadLocal { .. }
        | Statement::Module { .. }
        | Statement::Return(None) => {}
    }
}

fn scan_query_op(op: &crate::parser::ast::QueryOp, instantiations: &mut GenericInstantiations) {
    use crate::parser::ast::QueryOp;
    match op {
        QueryOp::Insert { assigns } | QueryOp::Update { assigns, .. } => {
            for (_, expression) in assigns {
                scan_expression(expression, instantiations);
            }
            if let QueryOp::Update { condition, .. } = op {
                scan_expression(condition, instantiations);
            }
        }
        QueryOp::Delete { condition } => scan_expression(condition, instantiations),
        QueryOp::Get(get) => {
            scan_expression(&get.condition, instantiations);
            for statement in &get.body {
                scan_statement(statement, instantiations);
            }
        }
        QueryOp::Export { .. } | QueryOp::Import { .. } => {}
    }
}

fn scan_expression(expression: &Expression, instantiations: &mut GenericInstantiations) {
    match expression {
        Expression::Literal { lit, .. } => {
            if let crate::parser::ast::Literal::List(elements)
            | crate::parser::ast::Literal::Tuple(elements) = lit
            {
                for element in elements {
                    scan_expression(element, instantiations);
                }
            }
        }
        Expression::Identifier(identifier) => scan_type(&identifier.data_type, instantiations),
        Expression::BinaryOp {
            left,
            right,
            data_type,
            ..
        } => {
            scan_type(data_type, instantiations);
            scan_expression(left, instantiations);
            scan_expression(right, instantiations);
        }
        Expression::UnaryOp {
            operand, data_type, ..
        } => {
            scan_type(data_type, instantiations);
            scan_expression(operand, instantiations);
        }
        Expression::NamedArg {
            value, data_type, ..
        } => {
            scan_type(data_type, instantiations);
            scan_expression(value, instantiations);
        }
        Expression::Call {
            args,
            type_args,
            data_type,
            ..
        } => {
            scan_type(data_type, instantiations);
            for type_arg in type_args {
                scan_type(type_arg, instantiations);
            }
            for arg in args {
                scan_expression(arg, instantiations);
            }
        }
        Expression::List {
            elements,
            element_type,
            data_type,
        } => {
            scan_type(element_type, instantiations);
            scan_type(data_type, instantiations);
            for element in elements {
                scan_expression(element, instantiations);
            }
        }
        Expression::Dict {
            entries,
            key_type,
            value_type,
            data_type,
        } => {
            scan_type(key_type, instantiations);
            scan_type(value_type, instantiations);
            scan_type(data_type, instantiations);
            for (key, value) in entries {
                scan_expression(key, instantiations);
                scan_expression(value, instantiations);
            }
        }
        Expression::Tuple {
            elements,
            data_type,
        } => {
            scan_type(data_type, instantiations);
            for element in elements {
                scan_expression(element, instantiations);
            }
        }
        Expression::Index {
            target,
            index,
            data_type,
        } => {
            scan_type(data_type, instantiations);
            scan_expression(target, instantiations);
            scan_expression(index, instantiations);
        }
        Expression::MemberAccess {
            target, data_type, ..
        } => {
            scan_type(data_type, instantiations);
            scan_expression(target, instantiations);
        }
        Expression::Closure {
            params,
            body,
            return_type,
            capture,
            ..
        } => {
            for (_, param_type) in params {
                scan_type(param_type, instantiations);
            }
            for (_, capture_type) in capture {
                scan_type(capture_type, instantiations);
            }
            scan_type(return_type, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
        Expression::Reference {
            expr,
            data_type,
            referenced_type,
            ..
        } => {
            scan_type(data_type, instantiations);
            scan_type(referenced_type, instantiations);
            scan_expression(expr, instantiations);
        }
        Expression::Dereference { expr, data_type } => {
            scan_type(data_type, instantiations);
            scan_expression(expr, instantiations);
        }
        Expression::Box { value, data_type } => {
            scan_type(data_type, instantiations);
            scan_expression(value, instantiations);
        }
        Expression::Pipeline {
            input,
            stage,
            data_type,
            ..
        } => {
            scan_type(data_type, instantiations);
            scan_expression(input, instantiations);
            scan_expression(stage, instantiations);
        }
        Expression::Try { expr, data_type } => {
            scan_type(data_type, instantiations);
            scan_expression(expr, instantiations);
        }
        Expression::Ok { value, data_type }
        | Expression::Err { value, data_type }
        | Expression::Some { value, data_type } => {
            scan_type(data_type, instantiations);
            scan_expression(value, instantiations);
        }
        Expression::Match {
            value,
            cases,
            default,
            data_type,
        } => {
            scan_type(data_type, instantiations);
            scan_expression(value, instantiations);
            for (pattern, body) in cases {
                scan_expression(pattern, instantiations);
                scan_expression(body, instantiations);
            }
            scan_expression(default, instantiations);
        }
        Expression::EnumVariantPath {
            enum_name,
            data_type,
            ..
        } => {
            instantiations.record_enum(enum_name);
            scan_type(data_type, instantiations);
        }
        Expression::EnumVariant {
            enum_name,
            payloads,
            data_type,
            ..
        } => {
            instantiations.record_enum(enum_name);
            scan_type(data_type, instantiations);
            for payload in payloads {
                scan_expression(payload, instantiations);
            }
        }
        Expression::Ascription {
            expr,
            target,
            data_type,
            ..
        } => {
            scan_type(target, instantiations);
            scan_type(data_type, instantiations);
            scan_expression(expr, instantiations);
        }
        Expression::UseMacro { inner } | Expression::MacroCall { inner } => {
            scan_expression(inner, instantiations);
        }
        Expression::Catch { body, data_type } => {
            scan_type(data_type, instantiations);
            for statement in body {
                scan_statement(statement, instantiations);
            }
        }
    }
}

fn scan_type(data_type: &DataType, instantiations: &mut GenericInstantiations) {
    match data_type {
        DataType::StructNamed(name) => instantiations.record_struct(name),
        DataType::EnumNamed(name) => instantiations.record_enum(name),
        DataType::Vector { element_type, .. } | DataType::Slice { element_type } => {
            scan_type(element_type, instantiations);
        }
        DataType::Array { element_type, .. } => scan_type(element_type, instantiations),
        DataType::Map {
            key_type,
            value_type,
        } => {
            scan_type(key_type, instantiations);
            scan_type(value_type, instantiations);
        }
        DataType::Ref { inner } | DataType::RefMut { inner } => scan_type(inner, instantiations),
        DataType::Pointer(inner) => scan_type(inner, instantiations),
        DataType::Result { ok, err } => {
            scan_type(ok, instantiations);
            scan_type(err, instantiations);
        }
        DataType::Maybe { inner } => scan_type(inner, instantiations),
        DataType::Box { inner } => scan_type(inner, instantiations),
        DataType::Atomic { inner } => scan_type(inner, instantiations),
        DataType::Closure {
            params,
            return_type,
        } => {
            for param in params {
                scan_type(param, instantiations);
            }
            scan_type(return_type, instantiations);
        }
        _ => {}
    }
}
