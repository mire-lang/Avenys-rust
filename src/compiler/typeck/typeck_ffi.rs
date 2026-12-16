//! The types that cross the boundary with C.
//!
//! A function of C takes its arguments and answers its result in the types C
//! knows: numbers, pointers and structs of numbers. A type of Mire that has
//! no shape in C — a vector, a map — cannot cross the boundary as a value.
//!
//! A struct crosses the boundary by value when every one of its fields is a
//! number: the struct of C and the struct of Mire then have the same shape,
//! and the compiler hands the fields over one by one.

use super::TypeChecker;
use crate::error::{Result, type_error_at_span};
use crate::parser::ast::{DataType, Expression};
use crate::types::ffi::is_c_compatible;

impl TypeChecker {
    /// Whether a struct crosses the boundary by value.
    ///
    /// It does when every one of its fields is a number or a raw pointer: the
    /// struct of C and the struct of Mire then have the same shape. The
    /// fields it inherits count: the struct of C holds them too.
    pub(super) fn struct_is_c_compatible(&self, type_name: &str) -> bool {
        let (base, _) = Self::split_nominal_type_args(type_name);
        // A struct that is not declared here (it comes from another module) is
        // checked when that module is checked.
        if !self.classes.contains_key(base) {
            return true;
        }
        self.all_class_fields(base)
            .iter()
            .all(|field| crate::types::ffi::is_c_field(&field.data_type))
    }

    /// Every field of a type, the ones it inherits included.
    fn all_class_fields(&self, type_name: &str) -> Vec<&crate::compiler::typeck::ClassFieldSig> {
        let mut fields = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut current = Some(type_name.to_string());
        while let Some(name) = current {
            let (base, _) = Self::split_nominal_type_args(&name);
            let base = base.to_string();
            if !seen.insert(base.clone()) {
                break;
            }
            let Some(class) = self.classes.get(&base) else {
                break;
            };
            fields.extend(class.fields.iter());
            current = class.parent.clone();
        }
        fields
    }

    /// The field of a struct that has no shape in C.
    fn first_incompatible_field(&self, type_name: &str) -> Option<String> {
        let (base, _) = Self::split_nominal_type_args(type_name);
        self.all_class_fields(base)
            .into_iter()
            .find(|field| !crate::types::ffi::is_c_field(&field.data_type))
            .map(|field| field.name.clone())
    }

    /// Checks that the types of a function of C have a shape in C.
    ///
    /// A struct crosses by value when all of its fields are numbers. A
    /// callback crosses as a pointer to a function of C: its signature says
    /// what C calls it with.
    pub(super) fn check_extern_signature(
        &self,
        name: &str,
        params: &[DataType],
        return_type: &DataType,
    ) -> Result<()> {
        for param in params {
            self.check_extern_type(name, param, false)?;
        }
        self.check_extern_type(name, return_type, true)
    }

    /// Checks that one type of a function of C has a shape in C.
    ///
    /// `is_result` says whether the type is the answer of the function. A
    /// callback can only cross as an argument: C calls it, so the answer of
    /// the function of C is a value C can hold, never another callback.
    fn check_extern_type(
        &self,
        name: &str,
        data_type: &DataType,
        is_result: bool,
    ) -> Result<()> {
        match data_type {
            DataType::StructNamed(type_name) => {
                if self.struct_is_c_compatible(type_name) {
                    return Ok(());
                }
                let field = self
                    .first_incompatible_field(type_name)
                    .unwrap_or_else(|| "?".to_string());
                Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Type of '{}' cannot cross the boundary with C: the field '{}' of '{}' has no shape in C",
                        name, field, type_name
                    ),
                ))
            }
            DataType::Closure { params, return_type } => {
                if is_result {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "The answer of '{}' cannot cross the boundary with C: C calls a callback, it does not hand one back",
                            name
                        ),
                    ));
                }
                for param in params {
                    if !is_c_compatible(param) {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "The callback of '{}' cannot cross the boundary with C: its signature has a type with no shape in C",
                                name
                            ),
                        ));
                    }
                }
                if !is_c_compatible(return_type) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "The callback of '{}' cannot cross the boundary with C: its answer has no shape in C",
                            name
                        ),
                    ));
                }
                Ok(())
            }
            DataType::Function => Err(type_error_at_span(
                self.current_span,
                format!(
                    "The callback of '{}' cannot cross the boundary with C: its signature has to be written",
                    name
                ),
            )),
            other => {
                if is_c_compatible(other) {
                    return Ok(());
                }
                Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Type of '{}' cannot cross the boundary with C: {:?} has no shape in C",
                        name, other
                    ),
                ))
            }
        }
    }

    /// Checks the callbacks that cross the boundary with C.
    ///
    /// A callback crosses as a plain function pointer, and a function pointer
    /// carries no environment: the callback has to be a function of the
    /// program, or a closure that captures nothing.
    pub(super) fn check_c_callbacks(&self, name: &str, args: &[Expression]) -> Result<()> {
        let canonical = crate::canonical_fn_name(name);
        if !self.extern_declared_fns.contains(&canonical) {
            return Ok(());
        }
        let Some(sig) = self.functions.get(&canonical) else {
            return Ok(());
        };
        for (param, arg) in sig.params.iter().zip(args.iter()) {
            if !matches!(param, DataType::Closure { .. }) {
                continue;
            }
            match arg {
                Expression::Identifier(ident) => {
                    if self.lookup_var(&ident.name).is_some() {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "The callback of '{}' must be a function of the program, not the variable '{}': a function pointer of C cannot carry a closure",
                                name, ident.name
                            ),
                        ));
                    }
                    if self.lookup_function_name(&ident.name).is_none() {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!("The callback of '{}' must be a function of the program", name),
                        ));
                    }
                }
                Expression::Closure { capture, .. } => {
                    if !capture.is_empty() {
                        return Err(type_error_at_span(
                            self.current_span,
                            "A callback that crosses the boundary with C cannot capture: the function pointer of C has nowhere to keep what it captured".to_string(),
                        ));
                    }
                }
                _ => {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "The callback of '{}' must be a function of the program or a closure that captures nothing",
                            name
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
}
