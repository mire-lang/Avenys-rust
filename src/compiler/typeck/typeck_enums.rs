use super::*;
use crate::error::type_error_at_span;

impl TypeChecker {
    pub(super) fn check_enum_variant_call_with_bindings(
        &self,
        variant_name: &str,
        variant_sig: &EnumVariantSig,
        bindings: &HashMap<String, DataType>,
        arg_types: &[DataType],
    ) -> Result<()> {
        if variant_sig.payload_types.len() != arg_types.len() {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Enum variant '{}' expects {} values, got {}",
                    variant_name,
                    variant_sig.payload_types.len(),
                    arg_types.len()
                ),
            ));
        }
        for (index, (expected, actual)) in variant_sig
            .payload_types
            .iter()
            .map(|ty| self.substitute_generics(ty, bindings))
            .zip(arg_types.iter())
            .enumerate()
        {
            if !self.is_assignable(&expected, actual) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Enum variant '{}' value {} expects {:?}, got {:?}",
                        variant_name,
                        index + 1,
                        expected,
                        actual
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Checks and normalizes the payloads of an enum-variant construction.
    ///
    /// `bindings` maps the type parameters of the enum to the concrete types of
    /// the instantiation (`T -> i64`), so a generic payload is checked and
    /// laid out at the instantiated type rather than at the declared one.
    pub(super) fn normalize_enum_variant_payloads(
        &mut self,
        variant_name: &str,
        variant_sig: &EnumVariantSig,
        bindings: &HashMap<String, DataType>,
        payloads: &mut Vec<Expression>,
    ) -> Result<Vec<DataType>> {
        let has_named = payloads
            .iter()
            .any(|arg| matches!(arg, Expression::NamedArg { .. }));
        let has_positional = payloads
            .iter()
            .any(|arg| !matches!(arg, Expression::NamedArg { .. }));

        if has_named && has_positional {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Enum variant '{}' cannot mix named and positional arguments",
                    variant_name
                ),
            ));
        }

        if !has_named {
            let mut arg_types = Vec::with_capacity(payloads.len());
            for payload in payloads.iter_mut() {
                arg_types.push(self.check_expression(payload)?);
            }
            self.check_enum_variant_call_with_bindings(
                variant_name,
                variant_sig,
                bindings,
                &arg_types,
            )?;
            return Ok(arg_types);
        }

        let mut seen = HashSet::new();
        let mut named_values: HashMap<String, Expression> = HashMap::new();

        for payload in std::mem::take(payloads) {
            let Expression::NamedArg { name, value, .. } = payload else {
                unreachable!("named enum payload validation should reject mixed arguments");
            };

            if !seen.insert(name.clone()) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Enum variant '{}' received duplicate field '{}'",
                        variant_name, name
                    ),
                ));
            }

            if !variant_sig.payload_names.iter().any(|field| field == &name) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!("Enum variant '{}' has no field '{}'", variant_name, name),
                ));
            }

            named_values.insert(name, *value);
        }

        for field in &variant_sig.payload_names {
            if !named_values.contains_key(field) {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Enum variant '{}' is missing required field '{}'",
                        variant_name, field
                    ),
                ));
            }
        }

        let mut reordered_payloads = Vec::with_capacity(variant_sig.payload_names.len());
        let mut arg_types = Vec::with_capacity(variant_sig.payload_names.len());
        for field in &variant_sig.payload_names {
            let mut value = named_values
                .remove(field)
                .expect("enum payload field validated before reorder");
            let value_type = self.check_expression(&mut value)?;
            reordered_payloads.push(value);
            arg_types.push(value_type);
        }

        self.check_enum_variant_call_with_bindings(
            variant_name,
            variant_sig,
            bindings,
            &arg_types,
        )?;
        *payloads = reordered_payloads;
        Ok(arg_types)
    }

    /// Checks the shape of a match pattern against the type of the matched
    /// value.
    ///
    /// The guard of a guarded arm is *not* checked here. A guard may read the
    /// names the pattern binds, and those names only exist once the pattern
    /// has been bound, so the guard is checked separately by
    /// `check_match_guards`, after the bindings exist.
    pub(super) fn check_match_pattern(
        &mut self,
        pattern: &mut Expression,
        value_type: &DataType,
    ) -> Result<DataType> {
        match pattern {
            Expression::Call { name, args, .. } if name == "__match_guard" => {
                if args.len() != 2 {
                    return Err(type_error_at_span(
                        self.current_span,
                        "__match_guard expects pattern and guard".to_string(),
                    ));
                }
                self.check_match_pattern(&mut args[0], value_type)
            }
            Expression::Call { name, args, .. } if name == "__match_or" => {
                if args.len() != 2 {
                    return Err(type_error_at_span(
                        self.current_span,
                        "__match_or expects two patterns".to_string(),
                    ));
                }
                let left = self.check_match_pattern(&mut args[0], value_type)?;
                let right = self.check_match_pattern(&mut args[1], value_type)?;
                Self::unify_types(&left, &right)
            }
            Expression::Call { name, args, .. } if name == "__match_range" => {
                if args.len() != 2 {
                    return Err(type_error_at_span(
                        self.current_span,
                        "__match_range expects start and end".to_string(),
                    ));
                }
                let start_ty = self.check_expression(&mut args[0])?;
                let end_ty = self.check_expression(&mut args[1])?;
                if !Self::is_numeric(&start_ty) || !Self::is_numeric(&end_ty) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "match range bounds must be numeric, got {:?} and {:?}",
                            start_ty, end_ty
                        ),
                    ));
                }
                Self::unify_types(&start_ty, &end_ty)
            }
            // A tuple pattern takes the matched tuple apart: each element
            // pattern is checked against the element of the same position.
            Expression::Tuple { elements, data_type } => {
                let DataType::Tuple {
                    elements: value_elements,
                } = value_type
                else {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Tuple pattern cannot match a value of type {:?}",
                            value_type
                        ),
                    ));
                };
                if elements.len() != value_elements.len() {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Tuple pattern has {} element(s) but the value has {}",
                            elements.len(),
                            value_elements.len()
                        ),
                    ));
                }
                let mut checked = Vec::with_capacity(elements.len());
                for (element_pattern, element_type) in
                    elements.iter_mut().zip(value_elements.iter())
                {
                    checked.push(self.check_match_pattern(element_pattern, element_type)?);
                }
                *data_type = DataType::Tuple {
                    elements: checked,
                };
                Ok(value_type.clone())
            }
            // A bare name is a binding pattern: it accepts the matched value
            // and introduces the name. It is not a variable read, so it must
            // not be resolved against the enclosing scope.
            Expression::Identifier(_) => Ok(value_type.clone()),
            Expression::EnumVariantPath {
                enum_name,
                variant_name,
                data_type,
                ..
            } => {
                let full_name =
                    Self::canonical_enum_variant_name(&format!("{}.{}", enum_name, variant_name));
                if !self.enum_variants.contains_key(&full_name) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("Unknown enum variant '{}'", full_name),
                    ));
                }
                // A pattern may omit the instantiation and inherit it from the
                // matched value: `Opt.None` against an `Opt[i64]` scrutinee.
                let (enum_base, pattern_args) = Self::split_nominal_type_args(enum_name);
                let inherited = match value_type {
                    DataType::EnumNamed(value_name) => {
                        let (value_base, value_args) = Self::split_nominal_type_args(value_name);
                        if pattern_args.is_empty()
                            && !value_args.is_empty()
                            && value_base == enum_base
                        {
                            Some(value_name.clone())
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(inherited) = inherited {
                    *enum_name = inherited;
                }
                *data_type = DataType::EnumNamed(enum_name.clone());
                Ok(DataType::EnumNamed(enum_name.clone()))
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                data_type,
                ..
            } => {
                let full_name =
                    Self::canonical_enum_variant_name(&format!("{}.{}", enum_name, variant_name));
                let variant_sig = self.enum_variants.get(&full_name).cloned().ok_or_else(|| {
                    type_error_at_span(
                        self.current_span,
                        format!("Unknown enum variant '{}'", full_name),
                    )
                })?;
                let (enum_base, mut call_type_args) = Self::split_nominal_type_args(enum_name);
                // A pattern may inherit the instantiation from the matched
                // value instead of repeating it: `Opt.Some(value)` against an
                // `Opt[i64]` scrutinee.
                if call_type_args.is_empty()
                    && let DataType::EnumNamed(value_name) = value_type
                {
                    let (value_base, value_args) = Self::split_nominal_type_args(value_name);
                    if !value_args.is_empty() && value_base == enum_base {
                        call_type_args = value_args;
                    }
                }
                let bindings =
                    self.bindings_for_nominal_type_args(&variant_sig.type_params, &call_type_args)?;
                let mut arg_types = Vec::with_capacity(payloads.len());
                for (index, payload) in payloads.iter_mut().enumerate() {
                    if matches!(payload, Expression::Identifier(_)) {
                        arg_types.push(
                            self.substitute_generics(
                                variant_sig
                                    .payload_types
                                    .get(index)
                                    .cloned()
                                    .as_ref()
                                    .unwrap_or(&DataType::Unknown),
                                &bindings,
                            ),
                        );
                    } else {
                        arg_types.push(self.check_expression(payload)?);
                    }
                }
                self.check_enum_variant_call_with_bindings(
                    &full_name,
                    &variant_sig,
                    &bindings,
                    &arg_types,
                )?;
                if !call_type_args.is_empty() {
                    *enum_name =
                        crate::types::generics::instantiation_name(&enum_base, &call_type_args);
                }
                *data_type = DataType::EnumNamed(enum_name.clone());
                Ok(DataType::EnumNamed(enum_name.clone()))
            }
            _ => self.check_expression(pattern),
        }
    }

    /// Checks the guard of a guarded arm.
    ///
    /// The guard is a plain boolean expression. It is checked after the
    /// bindings of the pattern were inserted, so it may read the names the
    /// pattern introduces.
    pub(super) fn check_match_guards(&mut self, pattern: &mut Expression) -> Result<()> {
        match pattern {
            Expression::Call { name, args, .. } if name == "__match_guard" => {
                if args.len() != 2 {
                    return Err(type_error_at_span(
                        self.current_span,
                        "__match_guard expects pattern and guard".to_string(),
                    ));
                }
                let guard_type = self.check_expression(&mut args[1])?;
                if guard_type != DataType::Bool && guard_type != DataType::Unknown {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!("match guard must be bool, got {:?}", guard_type),
                    ));
                }
                self.check_match_guards(&mut args[0])
            }
            Expression::Call { name, args, .. } if name == "__match_or" => {
                for arg in args.iter_mut() {
                    self.check_match_guards(arg)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Inserts the names a match pattern introduces into the current scope.
    ///
    /// `value_type` is the type of the matched value; a bare name binds it.
    pub(super) fn insert_match_pattern_bindings(
        &mut self,
        case_expr: &Expression,
        value_type: &DataType,
    ) {
        match case_expr {
            // A bare name binds the matched value. `_` is the wildcard and
            // binds nothing.
            Expression::Identifier(identifier) => {
                if identifier.name != "_" {
                    self.insert_var(identifier.name.clone(), value_type.clone(), true);
                }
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
                    self.insert_match_pattern_bindings(element, &element_type);
                }
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                ..
            } => {
                let full_name =
                    Self::canonical_enum_variant_name(&format!("{}.{}", enum_name, variant_name));
                if let Some(variant_sig) = self.enum_variants.get(&full_name).cloned() {
                    let (enum_base, mut call_type_args) =
                        Self::split_nominal_type_args(enum_name);
                    // A pattern that leaves the instantiation out inherits it
                    // from the matched value: `Opt.Some(value)` against an
                    // `Opt[str]` scrutinee binds a string, not the type
                    // parameter. The bindings are inserted before the pattern
                    // is checked, so the instantiation has to be resolved
                    // here as well — otherwise the payload keeps the type
                    // parameter, and a payload of `str` is compared as an
                    // address instead of as a string.
                    if call_type_args.is_empty()
                        && let DataType::EnumNamed(value_name) = value_type
                    {
                        let (value_base, value_args) = Self::split_nominal_type_args(value_name);
                        if !value_args.is_empty() && value_base == enum_base {
                            call_type_args = value_args;
                        }
                    }
                    let bindings = self
                        .bindings_for_nominal_type_args(&variant_sig.type_params, &call_type_args)
                        .unwrap_or_default();
                    for (payload_expr, payload_type) in
                        payloads.iter().zip(variant_sig.payload_types.iter())
                    {
                        if let Expression::Identifier(id) = payload_expr {
                            self.insert_var(
                                id.name.clone(),
                                self.substitute_generics(payload_type, &bindings),
                                true,
                            );
                        }
                    }
                }
            }
            Expression::Call { name, args, .. } if name == "__match_guard" => {
                if let Some(inner) = args.first() {
                    self.insert_match_pattern_bindings(inner, value_type);
                }
            }
            Expression::Call { name, args, .. } if name == "__match_or" => {
                // Both sides of an or-pattern may bind names; the left one
                // wins when both bind the same name.
                for arg in args.iter() {
                    self.insert_match_pattern_bindings(arg, value_type);
                }
            }
            _ => {}
        }
    }
}
