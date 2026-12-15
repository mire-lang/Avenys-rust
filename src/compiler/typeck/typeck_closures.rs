use super::*;
use crate::error::type_error_at_span;
use crate::parser::ast::CaptureMode;

impl TypeChecker {
    pub(super) fn check_expression_allow_unknown_identifier(
        &mut self,
        expression: &mut Expression,
    ) -> Result<DataType> {
        match expression {
            Expression::Identifier(ident) => {
                if let Some((resolved, _)) = self.lookup_var(&ident.name) {
                    ident.data_type = resolved.clone();
                    Ok(resolved)
                } else {
                    ident.data_type = DataType::Unknown;
                    Ok(DataType::Unknown)
                }
            }
            Expression::BinaryOp {
                operator,
                left,
                right,
                data_type,
            } if Self::is_logical_operator(operator) => {
                let left_type = self.check_expression_allow_unknown_identifier(left)?;
                let right_type = self.check_expression_allow_unknown_identifier(right)?;
                let resolved = self.resolve_binary_type(operator, &left_type, &right_type)?;
                *data_type = resolved.clone();
                Ok(resolved)
            }
            _ => self.check_expression(expression),
        }
    }

    pub(super) fn closure_return_type(expr: &Expression, context: &str) -> Result<DataType> {
        if let Expression::Closure { return_type, .. } = expr {
            Ok(return_type.clone())
        } else {
            Err(type_error(
                0,
                0,
                format!("{} must be represented as a closure in the AST", context),
            ))
        }
    }

    pub(super) fn infer_list_element_type(list_type: DataType) -> Result<DataType> {
        match list_type {
            DataType::Vector { element_type, .. } => Ok(*element_type),
            DataType::Array { element_type, .. } => Ok(*element_type),
            DataType::Slice { element_type } => Ok(*element_type),
            DataType::List => Ok(DataType::Anything),
            other => Err(type_error(
                0,
                0,
                format!(
                    "High-order list function expects vec/arr/slice input, got {:?}",
                    other
                ),
            )),
        }
    }

    /// Resolves the bindings a closure captures and the mode it takes each one
    /// in. An explicit `with (...)` clause names the captures and their modes;
    /// without one the closure captures the free variables of its body by
    /// value, exactly as it always did.
    pub(super) fn resolve_closure_captures(
        &mut self,
        body: &[Statement],
        params: &[(String, DataType)],
        capture: &mut Vec<(String, DataType)>,
        capture_modes: &mut Vec<(String, CaptureMode)>,
    ) -> Result<()> {
        let explicit: Vec<(String, CaptureMode)> = capture_modes.clone();
        let captures = if explicit.is_empty() {
            self.collect_captures(body, params, capture)
        } else {
            let mut captures = Vec::new();
            for (name, mode) in &explicit {
                let Some((data_type, is_mutable)) = self.lookup_var(name) else {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Closure `with` clause captures unknown binding '{}'",
                            name
                        ),
                    ));
                };
                if *mode == CaptureMode::RefMut && !is_mutable {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Closure captures '{}' mutably, but it is not declared `mut`",
                            name
                        ),
                    ));
                }
                captures.push((name.clone(), data_type));
            }
            captures
        };
        *capture = captures;
        if explicit.is_empty() {
            // No clause: the implicit capture keeps its historical behaviour,
            // which the borrow checker treats as a shared borrow. Leaving the
            // mode list empty signals "captured by value, not requested".
            capture_modes.clear();
            return Ok(());
        }
        // Keep the modes aligned with the (sorted) capture order so lowering
        // and codegen agree on which env slot holds a pointer.
        let requested: HashMap<String, CaptureMode> = explicit.into_iter().collect();
        *capture_modes = capture
            .iter()
            .map(|(name, _)| {
                (
                    name.clone(),
                    requested.get(name).copied().unwrap_or(CaptureMode::Move),
                )
            })
            .collect();
        Ok(())
    }

    pub(super) fn check_closure_with_expected_params(
        &mut self,
        expr: &mut Expression,
        expected_params: &[DataType],
        context: &str,
    ) -> Result<DataType> {
        let Expression::Closure {
            params,
            body,
            return_type,
            capture,
            capture_modes,
        } = expr
        else {
            return Err(type_error_at_span(
                self.current_span,
                format!("{} expects a closure argument", context),
            ));
        };

        if params.len() != expected_params.len() {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "{} expects a closure with {} parameter(s), got {}",
                    context,
                    expected_params.len(),
                    params.len()
                ),
            ));
        }

        self.push_scope();

        self.resolve_closure_captures(body, params, capture, capture_modes)?;

        for (name, data_type) in capture.iter() {
            self.insert_var(name.clone(), data_type.clone(), true);
        }

        for ((name, param_type), expected_type) in params.iter_mut().zip(expected_params.iter()) {
            let resolved = Self::unify_types(param_type, expected_type)?;
            *param_type = resolved.clone();
            self.insert_var(name.clone(), resolved, true);
        }

        self.return_type_stack.push(return_type.clone());
        self.check_statements(body)?;
        if !statements_contain_explicit_return(body)
            && let Some(expr) = implicit_return_expression_mut(body)
        {
            let tail_type = self.check_expression(expr)?;
            if let Some(current) = self.return_type_stack.last_mut() {
                let unified = Self::unify_types(current, &tail_type)?;
                *current = unified;
            }
        }
        let inferred_return = self.return_type_stack.pop().unwrap_or(DataType::Unknown);

        if *return_type == DataType::Unknown {
            *return_type = inferred_return.clone();
        } else if inferred_return != DataType::Unknown
            && !self.is_assignable(return_type, &inferred_return)
        {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "{} return type mismatch: declared {:?}, inferred {:?}",
                    context, return_type, inferred_return
                ),
            ));
        }

        self.pop_scope();
        Ok(return_type.clone())
    }
}
