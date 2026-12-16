use crate::builtins::is_unimplemented_builtin;
use crate::error::{ErrorKind, MireError, Result, type_error_at_span};
use crate::parser::ast::{DataType, Expression, Literal, Statement};

use crate::compiler::typeck::{FunctionSig, TypeChecker};
impl TypeChecker {
    pub(super) fn infer_collection_call(
        &self,
        name: &str,
        arg_types: &[DataType],
        data_type: &mut DataType,
    ) -> Result<Option<DataType>> {
        // Collection helpers have special type inference, but a real function
        // supplied by the program or a loaded module must take precedence.
        let mut candidate = name.to_string();
        loop {
            if self.functions.contains_key(&candidate) {
                return Ok(None);
            }
            let Some(stripped) = Self::strip_root_namespace(&candidate) else {
                break;
            };
            if stripped == candidate {
                break;
            }
            candidate = stripped;
        }

        if is_unimplemented_builtin(name) {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "builtin '{}' is registered but has no compiler lowering",
                    name
                ),
            ));
        }

        if name == "dicts.get" {
            let resolved = match arg_types.first().cloned().unwrap_or(DataType::Unknown) {
                DataType::Map { value_type, .. } => *value_type,
                DataType::Dict => arg_types.get(2).cloned().unwrap_or(DataType::Anything),
                _ => arg_types.get(2).cloned().unwrap_or(DataType::Anything),
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "dicts.set" {
            let key_type = arg_types.get(1).cloned().unwrap_or(DataType::Anything);
            let value_type = arg_types.get(2).cloned().unwrap_or(DataType::Anything);
            let resolved = match arg_types.first().cloned().unwrap_or(DataType::Unknown) {
                DataType::Map {
                    key_type,
                    value_type: existing_value,
                } => DataType::Map {
                    key_type,
                    value_type: Box::new(Self::unify_types(&existing_value, &value_type)?),
                },
                _ => DataType::Map {
                    key_type: Box::new(key_type),
                    value_type: Box::new(value_type),
                },
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "lists.get" {
            let arg_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            let resolved = match arg_type {
                DataType::Vector { element_type, .. } => *element_type,
                DataType::List | DataType::Unknown | DataType::Anything => DataType::Anything,
                other => {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("lists.get expects vec/vec! input, got {:?}", other),
                    ));
                }
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "contains" || name == "strings.contains" {
            let haystack_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            if !matches!(
                haystack_type,
                DataType::Str
                    | DataType::Vector { .. }
                    | DataType::List
                    | DataType::Dict
                    | DataType::Map { .. }
                    | DataType::Unknown
                    | DataType::Anything
            ) {
                return Err(MireError::new(ErrorKind::Backend {
                    span: self.current_span,
                    message: format!(
                        "contains(...) is not implemented for type {:?}",
                        haystack_type
                    ),
                }));
            }
            *data_type = DataType::Bool;
            return Ok(Some(DataType::Bool));
        }

        if name == "lists.push" {
            let list_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            let value_type = arg_types.get(1).cloned().unwrap_or(DataType::Unknown);
            let resolved = match list_type {
                DataType::Vector {
                    element_type,
                    dynamic: true,
                } => DataType::Vector {
                    element_type: Box::new(Self::unify_types(&element_type, &value_type)?),
                    dynamic: true,
                },
                DataType::Vector {
                    dynamic: false,
                    element_type,
                } => DataType::Vector {
                    element_type: Box::new(Self::unify_types(&element_type, &value_type)?),
                    dynamic: true,
                },
                DataType::List | DataType::Unknown => DataType::Vector {
                    element_type: Box::new(value_type),
                    dynamic: true,
                },
                other => {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("lists.push expects vec[T], got {:?}", other),
                    ));
                }
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "lists.slice" {
            let list_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            let resolved = match list_type {
                DataType::Vector { element_type, .. } => DataType::Vector {
                    element_type: element_type.clone(),
                    dynamic: true,
                },
                DataType::List => DataType::Vector {
                    element_type: Box::new(DataType::Unknown),
                    dynamic: true,
                },
                other => {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("lists.slice expects vector input, got {:?}", other),
                    ));
                }
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "lists.pop" || name == "lists.first" || name == "lists.last" {
            let list_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            let resolved = match list_type {
                DataType::Vector { element_type, .. } => *element_type,
                DataType::List | DataType::Unknown | DataType::Anything => DataType::Anything,
                other => {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("{} expects vec[T] input, got {:?}", name, other),
                    ));
                }
            };
            *data_type = resolved.clone();
            return Ok(Some(resolved));
        }

        if name == "lists.is_empty" {
            return Ok(Some(DataType::Bool));
        }

        if name == "lists.append" {
            return Ok(Some(DataType::None));
        }

        if name == "strings.join" {
            let parts_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
            let sep_type = arg_types.get(1).cloned().unwrap_or(DataType::Unknown);
            if !matches!(
                parts_type,
                DataType::Vector { .. } | DataType::List | DataType::Unknown | DataType::Anything
            ) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!("strings.join expects vec input, got {:?}", parts_type),
                ));
            }
            if sep_type != DataType::Str && sep_type != DataType::Unknown {
                return Err(type_error_at_span(
                    self.current_span,
                    format!("strings.join separator expects Str, got {:?}", sep_type),
                ));
            }
            *data_type = DataType::Str;
            return Ok(Some(DataType::Str));
        }

        Ok(None)
    }
}

impl TypeChecker {
    pub(super) fn infer_function_or_builtin_call(
        &self,
        name: &str,
        arg_types: &[DataType],
        type_args: &mut Vec<DataType>,
        data_type: &mut DataType,
    ) -> Result<Option<DataType>> {
        // The inline methods of the language-level `maybe[T]` value are
        // builtins. The standard library carries a `maybe` handle under the
        // same names, so the receiver's own type says which one the call
        // means: a `maybe[T]` value reaches the inline form, and a pointer
        // reaches the library function.
        if let Some(ret) = Self::maybe_builtin_return(name, arg_types.first()) {
            if !self.is_builtin_allowed(name) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "builtin '{}' is not enabled in owl.toml [builtins].allow",
                        name
                    ),
                ));
            }
            *data_type = ret.clone();
            return Ok(Some(ret));
        }

        if let Some(sig) = self.functions.get(name).cloned() {
            match self.resolve_function_call(name, &sig, arg_types, type_args) {
                Ok(resolved) => {
                    *data_type = resolved.clone();
                    return Ok(Some(resolved));
                }
                Err(err) => {
                    if self.builtin_returns.contains_key(name) && !is_unimplemented_builtin(name) {
                        // User-defined function signature didn't match but a
                        // builtin exists (e.g. lists.len). Fall through to try
                        // the builtin return type, which may be more permissive.
                    } else {
                        return Err(err);
                    }
                }
            }
        }

        {
            let mut stripped = name.to_string();
            while let Some(next) = Self::strip_root_namespace(&stripped) {
                if next == stripped {
                    break;
                }
                if let Some(sig) = self.functions.get(&next).cloned() {
                    match self.resolve_function_call(&next, &sig, arg_types, type_args) {
                        Ok(resolved) => {
                            *data_type = resolved.clone();
                            return Ok(Some(resolved));
                        }
                        Err(err) => {
                            if !self.builtin_returns.contains_key(&next)
                                || is_unimplemented_builtin(&next)
                            {
                                return Err(err);
                            }
                        }
                    }
                }
                stripped = next;
            }
        }

        if let Some(ret) = self.builtin_returns.get(name).cloned() {
            if is_unimplemented_builtin(name) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "builtin '{}' is registered but has no compiler lowering",
                        name
                    ),
                ));
            }
            if !self.is_builtin_allowed(name) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "builtin '{}' is not enabled in owl.toml [builtins].allow",
                        name
                    ),
                ));
            }
            *data_type = ret.clone();
            return Ok(Some(ret));
        }

        if let Some(rest) = name.strip_prefix("std.")
            && let Some(ret) = self.builtin_returns.get(rest).cloned()
        {
            if is_unimplemented_builtin(rest) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "builtin '{}' is registered but has no compiler lowering",
                        name
                    ),
                ));
            }
            if !self.is_builtin_allowed(rest) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "builtin '{}' is not enabled in owl.toml [builtins].allow",
                        name
                    ),
                ));
            }
            *data_type = ret.clone();
            return Ok(Some(ret));
        }

        Ok(None)
    }

    /// The return type of an inline `maybe[T]` method.
    ///
    /// The method names are the ones the type checker routes a method call of
    /// a `maybe[T]` receiver to. The receiver has to be a `maybe[T]` value:
    /// the standard library's `maybe` is a handle, and its functions take a
    /// pointer.
    fn maybe_builtin_return(name: &str, receiver: Option<&DataType>) -> Option<DataType> {
        if !matches!(receiver, Some(DataType::Maybe { .. })) {
            return None;
        }
        match name {
            "maybe.is.some" | "maybe.is.none" => Some(DataType::Bool),
            "maybe.unwrap.i64" | "maybe.unwrap.or.i64" => Some(DataType::I64),
            "maybe.unwrap.str" | "maybe.unwrap.or.str" => Some(DataType::Str),
            "maybe.unwrap.f64" | "maybe.unwrap.or.f64" => Some(DataType::F64),
            "maybe.unwrap.ptr" | "maybe.unwrap.or.ptr" => {
                Some(DataType::Pointer(Box::new(DataType::Unknown)))
            }
            _ => None,
        }
    }

    /// Returns true when a builtin call is permitted by the project's
    /// `[builtins]` allowlist. When no allowlist is configured (the common
    /// case) every builtin is allowed, preserving existing behavior.
    fn is_builtin_allowed(&self, name: &str) -> bool {
        match &self.allowed_builtins {
            None => true,
            Some(allow) => {
                if allow.contains(name) {
                    return true;
                }
                // Also accept the bare name (after the last '.') so users can
                // list either `lists.len` or just `len`.
                match name.rsplit_once('.') {
                    Some((_, bare)) => allow.contains(bare),
                    None => false,
                }
            }
        }
    }

    pub(super) fn resolve_function_call(
        &self,
        display_name: &str,
        sig: &FunctionSig,
        arg_types: &[DataType],
        type_args: &mut Vec<DataType>,
    ) -> Result<DataType> {
        if sig.params.len() != arg_types.len() {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Function '{}' expects {} arguments, got {}",
                    display_name,
                    sig.params.len(),
                    arg_types.len()
                ),
            ));
        }

        let resolved_type_args = if sig.type_params.is_empty() {
            if !type_args.is_empty() {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Function '{}' is not generic; remove explicit type arguments",
                        display_name
                    ),
                ));
            }
            Vec::new()
        } else {
            self.resolve_generic_type_args(sig, type_args, arg_types)?
        };
        self.validate_generic_bounds(display_name, sig, &resolved_type_args)?;
        let generic_bindings = self.generic_bindings_from_args(sig, &resolved_type_args);

        for (idx, (expected, actual)) in sig
            .params
            .iter()
            .map(|param| self.substitute_generics(param, &generic_bindings))
            .zip(arg_types.iter())
            .enumerate()
        {
            if !self.is_assignable(&expected, actual) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Function '{}' argument {} expects {:?}, got {:?}",
                        display_name,
                        idx + 1,
                        expected,
                        actual
                    ),
                ));
            }
        }

        if !resolved_type_args.is_empty() {
            *type_args = resolved_type_args;
        }
        Ok(self.substitute_generics(&sig.return_type, &generic_bindings))
    }
}

impl TypeChecker {
    pub(super) fn infer_lifecycle_call(
        &self,
        name: &str,
        args: &[Expression],
        arg_types: &[DataType],
        data_type: &mut DataType,
    ) -> Result<Option<DataType>> {
        if name == "new::" {
            if args.is_empty() {
                if *data_type == DataType::Unknown {
                    return Err(type_error_at_span(
                        self.current_span,
                        "new::() requires a type annotation (:T)".to_string(),
                    ));
                }
                return Ok(Some(data_type.clone()));
            }
            if args.len() == 1 {
                *data_type = arg_types[0].clone();
                return Ok(Some(arg_types[0].clone()));
            }
            return Ok(None);
        }

        if name == "own::" {
            // The type written after the call is the payload type:
            // `own::(42) :i64` builds a `box[i64]`; `own::(p) :dyn Printable`
            // keeps the dyn target (Fase E). Without an annotation the payload
            // type is inferred from the single argument.
            let declared = data_type.clone();
            let payload = if args.is_empty() {
                if declared == DataType::Unknown {
                    return Err(type_error_at_span(
                        self.current_span,
                        "own::() requires a type annotation (:T)".to_string(),
                    ));
                }
                declared
            } else if args.len() == 1 {
                let value_ty = arg_types[0].clone();
                if declared == DataType::Unknown {
                    value_ty
                } else if let DataType::DynTrait { trait_name, .. } = &declared {
                    // Explicit construction of a trait object: the payload has
                    // to implement the skill, and the conversion is never
                    // implicit.
                    if !self.type_implements_skill(&value_ty, trait_name) {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "Type {:?} does not implement skill '{}'",
                                value_ty, trait_name
                            ),
                        ));
                    }
                    let result = declared;
                    *data_type = result.clone();
                    return Ok(Some(result));
                } else {
                    if !self.is_assignable(&declared, &value_ty) {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "own:: value type mismatch: declared {:?}, got {:?}",
                                declared, value_ty
                            ),
                        ));
                    }
                    declared
                }
            } else {
                return Ok(None);
            };
            self.validate_own_target_type(&payload)?;
            let result = DataType::Box {
                inner: Box::new(payload),
            };
            *data_type = result.clone();
            return Ok(Some(result));
        }

        if name == "move::"
            && let Some(first) = arg_types.first()
        {
            *data_type = first.clone();
            return Ok(Some(first.clone()));
        }

        if name == "drop::" {
            *data_type = DataType::None;
            return Ok(Some(DataType::None));
        }

        Ok(None)
    }

    pub(super) fn validate_new_target_type(&self, declared_type: &DataType) -> Result<()> {
        if matches!(
            declared_type,
            DataType::Array { .. } | DataType::Vector { .. } | DataType::Map { .. }
        ) {
            return Ok(());
        }

        Err(type_error_at_span(
            self.current_span,
            format!(
                "new:: only supports arr/vec/map targets, got {:?}",
                declared_type
            ),
        ))
    }

    /// Whether a type implements a skill.
    ///
    /// The trait object is explicit: a value is never turned into a `dyn`
    /// skill on its own, so the check is what `own::(x) :dyn Skill` relies on.
    pub(super) fn type_implements_skill(&self, data_type: &DataType, skill_name: &str) -> bool {
        let base = match data_type {
            DataType::StructNamed(name) | DataType::EnumNamed(name) => {
                Self::split_nominal_type_args(name).0.to_string()
            }
            _ => return false,
        };
        self.impl_traits
            .get(&base)
            .is_some_and(|skills| skills.contains(skill_name))
    }

    pub(super) fn validate_own_target_type(&self, inner_type: &DataType) -> Result<()> {        if matches!(
            inner_type,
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
                | DataType::Bool
                | DataType::Char
                | DataType::Str
                | DataType::Struct
                | DataType::StructNamed(_)
                | DataType::Enum
                | DataType::EnumNamed(_)
                | DataType::Array { .. }
                | DataType::Vector { .. }
                | DataType::Map { .. }
                // Inside a generic function the payload is still a type
                // parameter. It becomes concrete when the function is
                // monomorphized, so the allocation is validated then.
                | DataType::Generic(_)
        ) {
            return Ok(());
        }

        Err(type_error_at_span(
            self.current_span,
            format!("own:: target type {:?} is not heap-allocatable", inner_type),
        ))
    }
}

impl TypeChecker {
    fn variant_names_from_match_pattern(
        &self,
        pattern: &Expression,
        expected_enum: &str,
    ) -> Result<(Vec<String>, bool)> {
        match pattern {
            Expression::EnumVariantPath {
                enum_name,
                variant_name,
                ..
            }
            | Expression::EnumVariant {
                enum_name,
                variant_name,
                ..
            } => {
                // A generic enum carries the type arguments inside its name.
                // The declaration is keyed by the base name, so the comparison
                // and the coverage check use it too: `Opt` and `Opt[i64]` name
                // the same declaration.
                let (pattern_base, _) = Self::split_nominal_type_args(enum_name);
                let (expected_base, _) = Self::split_nominal_type_args(expected_enum);
                if pattern_base != expected_base {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Match pattern enum mismatch: expected '{}', got '{}'",
                            expected_enum, enum_name
                        ),
                    ));
                }
                Ok((vec![variant_name.clone()], true))
            }
            Expression::Call { name, args, .. } if name == "__match_guard" => {
                if let Some(inner) = args.first() {
                    // Guarded variants do not count as exhaustive coverage.
                    let (names, _) = self.variant_names_from_match_pattern(inner, expected_enum)?;
                    Ok((names, false))
                } else {
                    Ok((Vec::new(), false))
                }
            }
            Expression::Call { name, args, .. } if name == "__match_or" => {
                if args.len() != 2 {
                    return Ok((Vec::new(), false));
                }
                let (mut left, left_exhaustive) =
                    self.variant_names_from_match_pattern(&args[0], expected_enum)?;
                let (right, right_exhaustive) =
                    self.variant_names_from_match_pattern(&args[1], expected_enum)?;
                left.extend(right);
                Ok((left, left_exhaustive && right_exhaustive))
            }
            _ => Ok((Vec::new(), false)),
        }
    }

    fn enum_variant_names_for(&self, enum_name: &str) -> Vec<String> {
        // The variant table is keyed by the declaration's base name, while the
        // matched value of a generic enum carries its instantiation:
        // `Opt[i64]` has to look up the variants of `Opt`.
        let (base, _) = Self::split_nominal_type_args(enum_name);
        let prefix = format!("{base}.");
        self.enum_variants
            .keys()
            .filter_map(|full| full.strip_prefix(&prefix).map(ToOwned::to_owned))
            .collect()
    }

    /// True when a pattern matches every value, so the match needs no other
    /// arm to be exhaustive.
    ///
    /// A bare name is a binding pattern and accepts everything. A guarded arm
    /// never does: the guard can still reject the value.
    fn match_pattern_is_irrefutable(pattern: &Expression) -> bool {
        match pattern {
            Expression::Identifier(identifier) => identifier.name != "_",
            Expression::Call { name, args, .. } if name == "__match_or" => {
                args.iter().all(Self::match_pattern_is_irrefutable)
            }
            _ => false,
        }
    }

    pub(super) fn validate_match_coverage(
        &self,
        value_type: &DataType,
        cases: &[(Expression, Vec<Statement>)],
        has_default: bool,
    ) -> Result<()> {
        let DataType::EnumNamed(enum_name) = value_type else {
            return Ok(());
        };

        let mut covered = std::collections::HashSet::new();
        for (pattern, _) in cases {
            let (variant_names, counts_for_exhaustiveness) =
                self.variant_names_from_match_pattern(pattern, enum_name)?;
            if !counts_for_exhaustiveness {
                continue;
            }
            for variant_name in variant_names {
                if !covered.insert(variant_name.clone()) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Duplicate match arm for enum variant '{}.{}'",
                            enum_name, variant_name
                        ),
                    ));
                }
            }
        }

        if has_default {
            return Ok(());
        }

        // A binding pattern accepts every value, so the match is exhaustive
        // without a default arm.
        if cases
            .iter()
            .any(|(pattern, _)| Self::match_pattern_is_irrefutable(pattern))
        {
            return Ok(());
        }

        let all = self.enum_variant_names_for(enum_name);
        let missing: Vec<String> = all
            .into_iter()
            .filter(|name| !covered.contains(name))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }

        Err(type_error_at_span(
            self.current_span,
            format!(
                "Non-exhaustive match for enum '{}'; missing variants: {}",
                enum_name,
                missing.join(", ")
            ),
        ))
    }

    pub(super) fn validate_match_expr_coverage(
        &self,
        value_type: &DataType,
        cases: &[(Expression, Expression)],
        default: &Expression,
    ) -> Result<()> {
        let DataType::EnumNamed(enum_name) = value_type else {
            return Ok(());
        };

        let mut covered = std::collections::HashSet::new();
        for (pattern, _) in cases {
            let (variant_names, counts_for_exhaustiveness) =
                self.variant_names_from_match_pattern(pattern, enum_name)?;
            if !counts_for_exhaustiveness {
                continue;
            }
            for variant_name in variant_names {
                if !covered.insert(variant_name.clone()) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Duplicate match arm for enum variant '{}.{}'",
                            enum_name, variant_name
                        ),
                    ));
                }
            }
        }

        let has_default = !matches!(
            default,
            Expression::Literal {
                lit: Literal::None,
                ..
            }
        );
        if has_default {
            return Ok(());
        }

        // A binding pattern accepts every value, so the match is exhaustive
        // without a default arm.
        if cases
            .iter()
            .any(|(pattern, _)| Self::match_pattern_is_irrefutable(pattern))
        {
            return Ok(());
        }

        let all = self.enum_variant_names_for(enum_name);
        let missing: Vec<String> = all
            .into_iter()
            .filter(|name| !covered.contains(name))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }

        Err(type_error_at_span(
            self.current_span,
            format!(
                "Non-exhaustive match expression for enum '{}'; missing variants: {}",
                enum_name,
                missing.join(", ")
            ),
        ))
    }

    /// Phase 3c: route `receiver.method(args)` to the underlying collection
    /// library call (e.g. `v.len()` -> `vec::len(v)`) by computing the
    /// namespaced target name. `method` is the bare method name (no receiver).
    /// Type-directed: the element/value type selects the `::i64`/`:str` variant
    /// of overloaded stdlib functions (e.g. `vec::contains::i64`).
    pub(super) fn builtin_method_target(receiver: &DataType, method: &str) -> Option<String> {
        let receiver = match receiver {
            DataType::Ref { inner } | DataType::RefMut { inner } => inner.as_ref(),
            other => other,
        };
        // `v.get::i64(1)` spells the type suffix, but the receiver's own type
        // decides it: the suffix in the call is decoration. A method with more
        // than one segment keeps them — `v.is::empty()` names the `is.empty`
        // member of the map namespace, and only a trailing type suffix is
        // decoration.
        let method = match method.rsplit_once('.') {
            Some((head, tail)) if is_type_suffix(tail) => head,
            _ => method,
        };
        match receiver {
            DataType::Vector { element_type, .. } => {
                let e = type_suffix(element_type);
                let name = match method {
                    "len" => return Some("vec.len".to_string()),
                    "contains" => format!("vec.contains.{e}"),
                    "get" => format!("vec.get.{e}"),
                    "set" => format!("vec.set.{e}"),
                    "push" => format!("vec.push.{e}"),
                    "first" => format!("vec.first.{e}"),
                    "last" => format!("vec.last.{e}"),
                    "index" => format!("vec.index.{e}"),
                    "remove" => "vec.remove".to_string(),
                    "clear" => "vec.clear".to_string(),
                    "sort" => "vec.sort".to_string(),
                    "reverse" => "vec.reverse".to_string(),
                    "unique" => "vec.unique".to_string(),
                    "flatten" => "vec.flatten".to_string(),
                    "concat" => "vec.concat".to_string(),
                    "join" => "vec.join".to_string(),
                    "slice" => "vec.slice".to_string(),
                    _ => return None,
                };
                Some(name)
            }
            DataType::Map { value_type, .. } => {
                let v = type_suffix(value_type);
                let name = match method {
                    "len" => return Some("map.len".to_string()),
                    "has" => return Some("map.has".to_string()),
                    "remove" => return Some("map.remove".to_string()),
                    "keys" => return Some("map.keys".to_string()),
                    "entries" => return Some("map.entries".to_string()),
                    "count" => return Some("map.count".to_string()),
                    "merge" => return Some("map.merge".to_string()),
                    "get" => format!("map.get.{v}"),
                    "set" => format!("map.set.{v}"),
                    "values" => format!("map.values.{v}"),
                    "is.empty" => "map.is.empty".to_string(),
                    _ => return None,
                };
                Some(name)
            }
            DataType::Str => Some(
                match method {
                    "len" => "str.len",
                    "contains" => "str.contains",
                    "index" => "str.index",
                    "replace" => "str.replace",
                    "replace.first" => "str.replace.first",
                    "starts.with" => "str.starts.with",
                    "ends.with" => "str.ends.with",
                    "trim" => "str.trim",
                    "strip" => "str.strip",
                    "upper" => "str.upper",
                    "lower" => "str.lower",
                    "pad.left" => "str.pad.left",
                    "pad.right" => "str.pad.right",
                    "split" => "str.split",
                    "substr" => "str.substr",
                    "repeat" => "str.repeat",
                    "copy" => "str.copy",
                    "is.empty" => "str.is.empty",
                    "concat" => "str.concat",
                    _ => return None,
                }
                .to_string(),
            ),
            DataType::Maybe { inner } => {
                let e = type_suffix(inner);
                let name = match method {
                    "is.some" => return Some("maybe.is.some".to_string()),
                    "is.none" => return Some("maybe.is.none".to_string()),
                    "unwrap" => format!("maybe.unwrap.{e}"),
                    "unwrap.or" => format!("maybe.unwrap.or.{e}"),
                    _ => return None,
                };
                Some(name)
            }
            _ => None,
        }
    }
}

/// Whether a segment of a method name is a type suffix.
///
/// The suffix is decoration: the receiver's own type picks the overload.
fn is_type_suffix(segment: &str) -> bool {
    matches!(segment, "i64" | "str" | "f64" | "ptr" | "bool" | "char")
}

fn type_suffix(t: &DataType) -> &'static str {
    match t {
        DataType::I64
        | DataType::I32
        | DataType::I16
        | DataType::I8
        | DataType::U64
        | DataType::U32 => "i64",
        DataType::Str => "str",
        DataType::Bool => "bool",
        DataType::F64 => "f64",
        DataType::Char => "char",
        _ => "i64",
    }
}
