use crate::canonical_fn_name;
use crate::error::{DiagnosticCode, Result, type_error_at_span, type_error_code_at_span};
use crate::parser::ast::{DataType, Expression, Identifier, Literal};

use crate::compiler::typeck::typeck_returns::{
    implicit_return_expression_mut, statements_contain_explicit_return,
};
use crate::compiler::typeck::typeck_type_parsing::data_type_name_for_diag;
use crate::compiler::typeck::{TypeChecker, type_error};
use std::collections::HashMap;
impl TypeChecker {
    pub(super) fn check_expression(&mut self, expression: &mut Expression) -> Result<DataType> {
        let span = super::location::expression_location(expression);
        if !span.is_unknown() {
            self.current_span = span;
        }
        match expression {
            Expression::Ascription {
                expr,
                target,
                data_type,
                explicit,
            } => {
                let inner = self.check_expression(expr)?;
                // `value :box` leaves the payload implicit: complete it from
                // the value, so the box knows what it stores (and how much to
                // allocate/free).
                if let DataType::Box { inner: target_inner } = target
                    && **target_inner == DataType::Unknown
                {
                    *target_inner = Box::new(inner.clone());
                    *data_type = target.clone();
                    return Ok(target.clone());
                }
                // `value as T` is the explicit cast. It may narrow or change
                // representation on purpose, so it skips the assignability
                // check; the lowering knows how to convert the scalar kinds.
                if *explicit {
                    if inner != DataType::Unknown && *target != DataType::Unknown {
                        let castable = |ty: &DataType| {
                            crate::types::unify::is_numeric(ty)
                                || matches!(
                                    ty,
                                    DataType::Char
                                        | DataType::Bool
                                        | DataType::Pointer(_)
                                )
                        };
                        if !castable(&inner) || !castable(target) {
                            return Err(type_error_at_span(
                                span,
                                format!(
                                    "Cannot cast {:?} as {:?}: a cast converts a scalar or a pointer",
                                    inner, target
                                ),
                            ));
                        }
                    }
                    *data_type = target.clone();
                    return Ok(target.clone());
                }
                if inner != DataType::Unknown && *target != DataType::Unknown {
                    // A value ascribed to a box type is put in a box: the
                    // payload of the box is the value, and the ascription is
                    // a coercion the checker accepts when the value fits the
                    // payload.
                    let boxing_ok = match target {
                        DataType::Box { inner: expected_inner } => {
                            **expected_inner != DataType::Unknown
                                && self.is_assignable(expected_inner, &inner)
                        }
                        _ => false,
                    };
                    let literal_ok = match &**expr {
                        Expression::Literal {
                            lit: Literal::Int(v),
                            ..
                        } => crate::types::unify::validate_int_literal_range(
                            target,
                            *v,
                            span.line,
                            span.column,
                        )
                        .is_ok(),
                        Expression::Literal {
                            lit: Literal::Float(_),
                            ..
                        } => {
                            matches!(target, DataType::F32 | DataType::F64)
                        }
                        // The unit literal is the empty `maybe`: it has no
                        // payload to carry, so it fits a `maybe[T]` whatever
                        // the payload type is.
                        Expression::Literal {
                            lit: Literal::None, ..
                        } => matches!(target, DataType::Maybe { .. }),
                        Expression::Literal { .. } => self.is_assignable(target, &inner),
                        _ => false,
                    };
                    if !literal_ok && !boxing_ok && !self.is_assignable(target, &inner) {
                        if crate::types::unify::is_numeric(target)
                            && crate::types::unify::is_numeric(&inner)
                        {
                            if let Expression::Literal {
                                lit: Literal::Int(v),
                                ..
                            } = &**expr
                            {
                                crate::types::unify::validate_int_literal_range(
                                    target,
                                    *v,
                                    span.line,
                                    span.column,
                                )?;
                            }
                            return Err(crate::types::errors::precision_loss(
                                span.line,
                                span.column,
                                target,
                                &inner,
                                Some(&format!(
                                    "(value :{})",
                                    crate::types::errors::pretty(target)
                                )),
                            ));
                        }
                        return Err(crate::types::errors::type_mismatch(
                            span.line,
                            span.column,
                            target,
                            &inner,
                            "type ascription",
                        ));
                    }
                }
                *data_type = target.clone();
                Ok(target.clone())
            }
            Expression::Literal { lit, .. } => Ok(Self::literal_type(lit)),
            Expression::Identifier(ident) => {
                if let Some((resolved, _)) = self.lookup_var(&ident.name) {
                    if ident.data_type == DataType::Unknown {
                        ident.data_type = resolved.clone();
                        return Ok(resolved);
                    }
                    return Ok(ident.data_type.clone());
                }
                if let Some(function_name) = self.lookup_function_name(&ident.name) {
                    if self.extern_declared_fns.contains(&function_name) {
                        return Err(type_error(
                            ident.line,
                            ident.column,
                            format!(
                                "Function '{}' is an extern declaration and cannot be used as a value",
                                ident.name
                            ),
                        ));
                    }
                    // A function used as a value is a closure with an empty
                    // environment: the signature comes from the declaration,
                    // so the value can be stored, handed to another function and
                    // called like any other closure.
                    let value_type = self.function_value_type(&function_name).ok_or_else(|| {
                        type_error(
                            ident.line,
                            ident.column,
                            format!(
                                "Function '{}' cannot be used as a value: a generic function has no single signature",
                                ident.name
                            ),
                        )
                    })?;
                    ident.data_type = value_type.clone();
                    return Ok(value_type);
                }
                Err(type_error(
                    ident.line,
                    ident.column,
                    format!("Unknown identifier '{}'", ident.name),
                ))
            }
            Expression::BinaryOp {
                operator,
                left,
                right,
                data_type,
            } => {
                // The parser stores an explicit expression ascription in this
                // slot. Preserve it instead of replacing it with the type
                // inferred solely from the operands (for example, `1 + f
                // :i64` where `f` is f64).
                let explicit_type = data_type.clone();
                let left_type = if Self::is_logical_operator(operator) {
                    self.check_expression_allow_unknown_identifier(left)?
                } else {
                    self.check_expression(left)?
                };
                let right_type = if Self::is_logical_operator(operator) {
                    self.check_expression_allow_unknown_identifier(right)?
                } else {
                    self.check_expression(right)?
                };
                // An operator is the call of a method of a skill. A type of
                // the program may implement the skill of the operator, and
                // then the operator reaches that implementation.
                if let Some(resolved) =
                    self.resolve_lang_item_binary(operator, &left_type, &right_type)?
                {
                    let resolved = if explicit_type == DataType::Unknown {
                        resolved
                    } else if self.is_assignable(&explicit_type, &resolved) {
                        explicit_type
                    } else {
                        return Err(crate::types::errors::type_mismatch(
                            span.line,
                            span.column,
                            &explicit_type,
                            &resolved,
                            "type ascription",
                        ));
                    };
                    *data_type = resolved.clone();
                    return Ok(resolved);
                }
                let inferred = self.resolve_binary_type(operator, &left_type, &right_type)?;
                let resolved = if explicit_type == DataType::Unknown {
                    inferred
                } else if self.is_assignable(&explicit_type, &inferred)
                    || (crate::types::unify::is_numeric(&explicit_type)
                        && crate::types::unify::is_numeric(&inferred))
                {
                    explicit_type
                } else {
                    return Err(crate::types::errors::type_mismatch(
                        span.line,
                        span.column,
                        &explicit_type,
                        &inferred,
                        "type ascription",
                    ));
                };
                *data_type = resolved.clone();
                Ok(resolved)
            }
            Expression::UnaryOp {
                operator,
                operand,
                data_type,
            } => {
                let operand_type = self.check_expression(operand)?;
                let resolved = match operator.as_str() {
                    "-" if Self::is_numeric(&operand_type) => operand_type,
                    "!" if Self::is_bool_like(&operand_type) => DataType::Bool,
                    "-" => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!("Unary '-' requires numeric operand, got {:?}", operand_type),
                        ));
                    }
                    _ => DataType::Unknown,
                };
                *data_type = resolved.clone();
                Ok(resolved)
            }
            Expression::NamedArg {
                value, data_type, ..
            } => {
                let resolved = self.check_expression(value)?;
                *data_type = resolved.clone();
                Ok(resolved)
            }
            Expression::UseMacro { inner } => {
                self.in_use_macro = true;
                let result = self.check_expression(inner);
                self.in_use_macro = false;
                result
            }
            Expression::MacroCall { inner } => {
                let name = match inner.as_ref() {
                    Expression::Call { name, .. } => Some(name.clone()),
                    _ => None,
                };
                if !name.as_ref().is_some_and(|n| self.macro_names.contains(n)) {
                    let label = name.unwrap_or_else(|| "?".to_string());
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0019,
                        format!(
                            "no macro named '{label}'\n\n\
                              (macros are declared with `@[macro!]` and invoked with `name!(...)`)"
                        ),
                    ));
                }
                let label = name.clone().unwrap_or_default();
                if !self.is_macro_allowed(&label) {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0021,
                        format!(
                            "macro '{label}' is not allowed in this project's [security].macros allowlist"
                        ),
                    ));
                }
                self.in_macro_call = true;
                let result = self.check_expression(inner);
                self.in_macro_call = false;
                result
            }
            Expression::Call {
                name,
                args,
                type_args,
                name_line,
                name_column,
                data_type,
            } if crate::bitcast_target(name).is_some() => {
                // `bitcast_target` only answers `Some` for a suffix that names a
                // real type, so no unknown-target case can reach here.
                let target = crate::bitcast_target(name).unwrap_or(DataType::Unknown);
                if args.len() != 1 {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "`bits::<T>(value)` takes exactly 1 argument, got {}",
                            args.len()
                        ),
                    ));
                }
                let source = self.check_expression(&mut args[0])?;
                let target_width = match target.bit_width() {
                    Some(w) => w,
                    None => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "`{}` is not a bitcastable type: expected one of \
                                 i8/i16/i32/i64/i128/u8/u16/u32/u64/u128/f32/f64",
                                data_type_name_for_diag(&target)
                            ),
                        ));
                    }
                };
                match source.bit_width() {
                    Some(w) if w == target_width => {}
                    Some(w) => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "cannot bitcast {} ({w}-bit) to {} ({target_width}-bit): \
                                 both sides must have the same width",
                                data_type_name_for_diag(&source),
                                data_type_name_for_diag(&target)
                            ),
                        ));
                    }
                    None => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "cannot bitcast {}: only plain scalars have a bit-level \
                                 representation",
                                data_type_name_for_diag(&source)
                            ),
                        ));
                    }
                }
                *data_type = target.clone();
                Ok(target)
            }
            Expression::Call {
                name,
                args,
                type_args,
                name_line,
                name_column,
                data_type,
            } => {
                // A qualified call into a `load!`-imported module is only
                // allowed when wrapped in `use!`. The qualifier may appear
                // with `::` (source) or `.` (after renaming).
                //
                // A call a module makes into itself is not a call into an
                // imported module: the loader gives the call the module's own
                // namespace, which is the namespace a call from outside would
                // use. The file the callee lives in tells the two apart.
                if !self.in_use_macro {
                    let qualifier = name
                        .split_once("::")
                        .or_else(|| name.split_once('.'))
                        .map(|(q, _)| q.to_string());
                    if let Some(qualifier) = qualifier
                        && self.load_local_modules.contains(&qualifier)
                        && !self.call_stays_inside_its_file(name)
                    {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "calls into module '{qualifier}' require `use!` \
                                 (e.g. `set x = use! {qualifier}::symbol(...)`)"
                            ),
                        ));
                    }
                }
                if !self.in_macro_call && self.macro_names.contains(&name.clone()) {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0020,
                        format!("macro '{name}' must be invoked with `!`: use `{name}!(...)`",),
                    ));
                }
                // Macro body sandbox: macro bodies cannot call extern functions
                // unless they are in the [security].externs allowlist.
                if self.in_macro_definition
                    && self.extern_fn_names.contains(&canonical_fn_name(name))
                    && !self.is_extern_allowed(name)
                {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0021,
                        format!(
                            "macro bodies cannot call extern function '{name}' (not in [security].externs allowlist)"
                        ),
                    ));
                }
                if name == "ireru" && *data_type != DataType::Unknown {
                    *data_type = data_type.clone();
                    return Ok(data_type.clone());
                }

                if name == "lists.fold" || name == "lists.map" || name == "lists.filter" {
                    return self.check_list_hof(name, args, data_type);
                }
                // The threads are compiler built-ins: the machine wants a
                // plain function pointer, and a closure is a function pointer
                // together with an environment the compiler allocates.
                if name == "thread.spawn" {
                    return self.check_thread_spawn(args, data_type);
                }
                if name == "thread.join" {
                    return self.check_thread_join(args, data_type);
                }
                if name == "call" {
                    if args.is_empty() {
                        return Err(type_error_at_span(
                            self.current_span,
                            "call expects at least a callback argument".to_string(),
                        ));
                    }
                    let (callback_expr, callback_args) = args
                        .split_first_mut()
                        .expect("call arguments were checked as non-empty");
                    match callback_expr {
                        Expression::Identifier(ident) => {
                            let callback_name = self
                                .lookup_function_alias(&ident.name)
                                .unwrap_or_else(|| ident.name.clone());
                            let callback_sig = self
                                .functions
                                .get(&callback_name)
                                .cloned()
                                .or_else(|| {
                                    let mut stripped = callback_name.clone();
                                    loop {
                                        if let Some(next) = Self::strip_root_namespace(&stripped) {
                                            if next == stripped {
                                                break None;
                                            }
                                            if let Some(sig) = self.functions.get(&next).cloned() {
                                                break Some(sig);
                                            }
                                            stripped = next;
                                        } else {
                                            break None;
                                        }
                                    }
                                })
                                .or_else(|| self.lookup_function_value_signature(&ident.name));
                            if callback_sig.is_none() {
                                if self
                                    .lookup_var(&ident.name)
                                    .is_some_and(|(ty, _)| ty == DataType::Function)
                                {
                                    return Err(type_error_at_span(
                                        self.current_span,
                                        format!(
                                            "call callback '{}' is typed as :function but its signature cannot be inferred",
                                            ident.name
                                        ),
                                    ));
                                }
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "call callback '{}' must be a known function, extern fn, or function value",
                                        callback_name
                                    ),
                                ));
                            }
                            let callback_sig = callback_sig.expect("checked is_some");
                            if callback_sig.params.len() != callback_args.len() {
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "call callback '{}' expects {} argument(s), got {}",
                                        callback_name,
                                        callback_sig.params.len(),
                                        callback_args.len()
                                    ),
                                ));
                            }
                            for (actual_expr, expected_ty) in
                                callback_args.iter_mut().zip(callback_sig.params.iter())
                            {
                                let actual_ty = self.check_expression(actual_expr)?;
                                if !self.is_assignable(expected_ty, &actual_ty) {
                                    return Err(type_error_at_span(
                                        self.current_span,
                                        format!(
                                            "call callback '{}' expects {:?}, got {:?}",
                                            callback_name, expected_ty, actual_ty
                                        ),
                                    ));
                                }
                            }
                            ident.data_type = self
                                .function_value_type(&callback_name)
                                .unwrap_or(DataType::Function);
                            *data_type = callback_sig.return_type.clone();
                            return Ok(callback_sig.return_type);
                        }
                        Expression::Closure {
                            params,
                            body,
                            return_type,
                            capture,
                            capture_modes,
                        } => {
                            if params.len() != callback_args.len() {
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "call closure expects {} argument(s), got {}",
                                        params.len(),
                                        callback_args.len()
                                    ),
                                ));
                            }
                            for ((_, param_ty), actual_expr) in
                                params.iter_mut().zip(callback_args.iter_mut())
                            {
                                let actual_ty = self.check_expression(actual_expr)?;
                                let resolved_param = Self::unify_types(param_ty, &actual_ty)?;
                                *param_ty = resolved_param.clone();
                                if !self.is_assignable(&resolved_param, &actual_ty) {
                                    return Err(type_error_at_span(
                                        self.current_span,
                                        format!(
                                            "call closure expects {:?}, got {:?}",
                                            resolved_param, actual_ty
                                        ),
                                    ));
                                }
                            }
                            self.push_scope();
                            self.resolve_closure_captures(
                                body,
                                params,
                                capture,
                                capture_modes,
                            )?;
                            for (name, data_type) in capture.iter() {
                                self.insert_var(name.clone(), data_type.clone(), true);
                            }
                            for (name, ptype) in params.iter() {
                                self.insert_var(name.clone(), ptype.clone(), true);
                            }
                            self.return_type_stack.push(return_type.clone());
                            self.check_statements(body)?;
                            let inferred_return =
                                self.return_type_stack.pop().unwrap_or(DataType::Unknown);
                            if *return_type == DataType::Unknown {
                                *return_type = inferred_return;
                            } else if inferred_return != DataType::Unknown
                                && !self.is_assignable(return_type, &inferred_return)
                            {
                                self.pop_scope();
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "call closure must return {:?}, got {:?}",
                                        return_type, inferred_return
                                    ),
                                ));
                            }
                            self.pop_scope();
                            *data_type = return_type.clone();
                            return Ok(return_type.clone());
                        }
                        callback_expr => {
                            let callback_ty = self.check_expression(callback_expr)?;
                            if !matches!(
                                callback_ty,
                                DataType::Function | DataType::Closure { .. } | DataType::Unknown
                            ) {
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "call expects function callback, got {:?}",
                                        callback_ty
                                    ),
                                ));
                            }
                            if let Some(callback_sig) =
                                self.function_signature_for_expr(callback_expr)
                            {
                                if callback_sig.params.len() != callback_args.len() {
                                    return Err(type_error_at_span(
                                        self.current_span,
                                        format!(
                                            "call callback expression expects {} argument(s), got {}",
                                            callback_sig.params.len(),
                                            callback_args.len()
                                        ),
                                    ));
                                }
                                for (actual_expr, expected_ty) in
                                    callback_args.iter_mut().zip(callback_sig.params.iter())
                                {
                                    let actual_ty = self.check_expression(actual_expr)?;
                                    if !self.is_assignable(expected_ty, &actual_ty) {
                                        return Err(type_error_at_span(
                                            self.current_span,
                                            format!(
                                                "call callback expression expects {:?}, got {:?}",
                                                expected_ty, actual_ty
                                            ),
                                        ));
                                    }
                                }
                                *data_type = callback_sig.return_type.clone();
                                return Ok(callback_sig.return_type);
                            }
                            if callback_ty == DataType::Function {
                                return Err(type_error_at_span(self.current_span,
                                    "call callback expression is :function but its signature cannot be inferred"
                                        .to_string(),
                                ));
                            }
                            for arg in callback_args.iter_mut() {
                                let _ = self.check_expression(arg)?;
                            }
                            *data_type = DataType::Unknown;
                            return Ok(DataType::Unknown);
                        }
                    }
                }

                // Phase 3c: builtin collection methods via `.method()` syntax.
                // `v.len()` parses to Call{ name: "v.len", args: [...] } (the
                // receiver identifier is folded into the dotted name). Rewrite
                // to the namespaced library call (e.g. "vec.len(v, ...)") with
                // the receiver prepended, then let normal resolution below handle
                // the rewritten call. Only fires for `ident.method` where `ident`
                // is a collection-typed local; struct methods and enum variants
                // fall through to their existing handlers untouched.
                // Overloaded methods like `v.get::i64(1)` parse as "v.get.i64"
                // (the parser converts `::` to `.`); the type suffix after the
                // second dot is handled by builtin_method_target which picks the
                // correct variant based on the receiver's actual element type.
                if let Some((receiver_name, method)) = name.split_once('.')
                    && let Some((receiver_ty, _)) = self.lookup_var(receiver_name)
                {
                    if let Some(target) = Self::builtin_method_target(&receiver_ty, method) {
                        let receiver = Expression::Identifier(Identifier {
                            name: receiver_name.to_string(),
                            data_type: receiver_ty.clone(),
                            line: *name_line,
                            column: *name_column,
                        });
                        args.insert(0, receiver);
                        *name = target;
                    }
                }

                let arg_types: Vec<DataType> = args
                    .iter_mut()
                    .map(|arg| self.check_expression(arg))
                    .collect::<Result<_>>()?;

                // A callback that crosses the boundary with C is a function
                // pointer, and a function pointer carries no environment.
                self.check_c_callbacks(name, args)?;

                if name == "__if_expr" {
                    if args.len() != 3 {
                        return Err(type_error_at_span(
                            self.current_span,
                            "__if_expr expects condition, then branch, and else branch".to_string(),
                        ));
                    }

                    let cond_type = arg_types.first().cloned().unwrap_or(DataType::Unknown);
                    if !Self::is_bool_like(&cond_type) {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!("If expression condition must be bool, got {:?}", cond_type),
                        ));
                    }

                    let then_type = Self::closure_return_type(&args[1], "__if_expr then")?;
                    let else_type = Self::closure_return_type(&args[2], "__if_expr else")?;
                    let resolved = Self::unify_types(&then_type, &else_type)?;
                    *data_type = resolved.clone();
                    return Ok(resolved);
                }

                if let Some(resolved) =
                    self.infer_lifecycle_call(name, args, &arg_types, data_type)?
                {
                    return Ok(resolved);
                }

                if let Some(resolved) = self.resolve_instance_method_call(name, &arg_types)? {
                    *data_type = resolved.clone();
                    return Ok(resolved);
                }

                if let Some(resolved) = self.infer_collection_call(name, &arg_types, data_type)? {
                    return Ok(resolved);
                }

                if let Some(resolved) =
                    self.infer_function_or_builtin_call(name, &arg_types, type_args, data_type)?
                {
                    return Ok(resolved);
                }

                let (base_name, nominal_type_args_from_name) = Self::split_nominal_type_args(name);
                let mut nominal_type_args = if !type_args.is_empty() {
                    type_args.clone()
                } else {
                    nominal_type_args_from_name
                };
                if let Some(class_sig) = self.classes.get(base_name).cloned() {
                    if nominal_type_args.is_empty()
                        && !class_sig.type_params.is_empty()
                        && let Some(ref impl_self_name) = self.impl_self_name
                    {
                        let (impl_base, _) = Self::split_nominal_type_args(impl_self_name);
                        if impl_base == base_name {
                            nominal_type_args = self
                                .impl_type_params
                                .iter()
                                .map(|p| DataType::Generic(p.clone()))
                                .collect();
                        }
                    }
                    // An omitted type argument list is inferred from the
                    // constructor's field values, the way a generic function's
                    // arguments infer its parameters.
                    if nominal_type_args.is_empty()
                        && !class_sig.type_params.is_empty()
                        && class_sig.fields.len() == arg_types.len()
                    {
                        let mut inferred = HashMap::new();
                        for (field, arg) in class_sig.fields.iter().zip(arg_types.iter()) {
                            self.infer_generic_from_pair(&field.data_type, arg, &mut inferred)?;
                        }
                        if class_sig
                            .type_params
                            .iter()
                            .all(|param| inferred.contains_key(param))
                        {
                            nominal_type_args = class_sig
                                .type_params
                                .iter()
                                .map(|param| inferred[param].clone())
                                .collect();
                        }
                    }
                    let bindings = self.bindings_for_nominal_type_args(
                        &class_sig.type_params,
                        &nominal_type_args,
                    )?;
                    self.validate_nominal_generic_bounds(
                        base_name,
                        &class_sig.type_param_bounds,
                        &bindings,
                    )?;
                    self.check_class_constructor_call_with_bindings(
                        name, &class_sig, &bindings, args, &arg_types,
                    )?;
                    let typed_name = if nominal_type_args.is_empty() {
                        base_name.to_string()
                    } else {
                        crate::types::generics::instantiation_name(base_name, &nominal_type_args)
                    };
                    *data_type = DataType::StructNamed(typed_name.clone());
                    return Ok(DataType::StructNamed(typed_name));
                }

                let canonical_variant = Self::canonical_enum_variant_name(name);
                if let Some(variant_sig) = self.enum_variants.get(&canonical_variant).cloned() {
                    let mut call_type_args = name
                        .split_once('.')
                        .map(|(n, _)| Self::split_nominal_type_args(n).1)
                        .unwrap_or_default();
                    let enum_base = canonical_variant
                        .split_once('.')
                        .map(|(e, _)| e)
                        .unwrap_or(canonical_variant.as_str());
                    // `Opt.Some(42)` names the instantiation through its
                    // payload, matching the inference a generic function gets
                    // from its arguments.
                    if call_type_args.is_empty()
                        && !variant_sig.type_params.is_empty()
                        && variant_sig.payload_types.len() == arg_types.len()
                    {
                        let mut inferred = HashMap::new();
                        for (payload, arg) in variant_sig.payload_types.iter().zip(arg_types.iter())
                        {
                            self.infer_generic_from_pair(payload, arg, &mut inferred)?;
                        }
                        if variant_sig
                            .type_params
                            .iter()
                            .all(|param| inferred.contains_key(param))
                        {
                            call_type_args = variant_sig
                                .type_params
                                .iter()
                                .map(|param| inferred[param].clone())
                                .collect();
                        }
                    }
                    let bindings = self.bindings_for_nominal_type_args(
                        &variant_sig.type_params,
                        &call_type_args,
                    )?;
                    self.validate_nominal_generic_bounds(
                        enum_base,
                        &variant_sig.type_param_bounds,
                        &bindings,
                    )?;
                    self.check_enum_variant_call_with_bindings(
                        name,
                        &variant_sig,
                        &bindings,
                        &arg_types,
                    )?;
                    let written_name = name
                        .split_once('.')
                        .map(|(enum_name, _)| enum_name.to_string())
                        .unwrap_or_else(|| name.clone());
                    let enum_name = if call_type_args.is_empty() {
                        written_name
                    } else {
                        crate::types::generics::instantiation_name(enum_base, &call_type_args)
                    };
                    *data_type = DataType::EnumNamed(enum_name.clone());
                    return Ok(DataType::EnumNamed(enum_name));
                }

                if let Some((var_type, _)) = self.lookup_var(name)
                    && matches!(var_type, DataType::Closure { .. } | DataType::Function)
                {
                    let closure_type = var_type.clone();
                    if let DataType::Closure {
                        params,
                        return_type,
                    } = closure_type
                    {
                        if params.len() != arg_types.len() {
                            return Err(type_error_at_span(
                                self.current_span,
                                format!(
                                    "Closure expects {} argument(s), got {}",
                                    params.len(),
                                    arg_types.len()
                                ),
                            ));
                        }
                        for (actual_ty, expected_ty) in arg_types.iter().zip(params.iter()) {
                            if !self.is_assignable(expected_ty, actual_ty) {
                                return Err(type_error_at_span(
                                    self.current_span,
                                    format!(
                                        "Closure expects {:?}, got {:?}",
                                        expected_ty, actual_ty
                                    ),
                                ));
                            }
                        }
                        *data_type = return_type.as_ref().clone();
                        return Ok(return_type.as_ref().clone());
                    }
                    // The binding carries the opaque `:function` type, so the
                    // signature is not written down in the type. The binding
                    // remembers the signature of the function it was given,
                    // and the call is checked against that one.
                    if let Some(sig) = self.lookup_function_value_signature(name) {
                        let mut type_args = Vec::new();
                        let resolved = self.resolve_function_call(name, &sig, &arg_types, &mut type_args)?;
                        *data_type = resolved.clone();
                        return Ok(resolved);
                    }
                }

                Err(type_error_at_span(
                    self.current_span,
                    format!("Unknown function '{}'", name),
                ))
            }
            Expression::List {
                elements,
                element_type,
                data_type,
            } => {
                if let DataType::Vector { dynamic: true, .. } = data_type.clone() {
                    return Ok(data_type.clone());
                }
                if let DataType::Array { .. } = data_type.clone() {
                    return Ok(data_type.clone());
                }
                let mut current = DataType::Unknown;
                for element in elements.iter_mut() {
                    let elem_type = self.check_expression(element)?;
                    current = Self::unify_types(&current, &elem_type)?;
                }
                *element_type = current.clone();
                *data_type = DataType::Vector {
                    element_type: Box::new(current.clone()),
                    dynamic: false,
                };
                Ok(data_type.clone())
            }
            Expression::Dict {
                entries,
                key_type,
                value_type,
                data_type,
            } => {
                if let DataType::Map { .. } = data_type.clone() {
                    return Ok(data_type.clone());
                }
                let mut kt = DataType::Unknown;
                let mut vt = DataType::Unknown;
                for (key, value) in entries.iter_mut() {
                    let next_key = self.check_expression(key)?;
                    let next_value = self.check_expression(value)?;
                    kt = Self::unify_types(&kt, &next_key)?;
                    vt = Self::unify_types(&vt, &next_value)?;
                }
                *key_type = kt.clone();
                *value_type = vt.clone();
                *data_type = DataType::Map {
                    key_type: Box::new(kt),
                    value_type: Box::new(vt),
                };
                Ok(data_type.clone())
            }
            Expression::Tuple {
                elements,
                data_type,
            } => {
                let mut element_types = Vec::with_capacity(elements.len());
                for element in elements.iter_mut() {
                    element_types.push(self.check_expression(element)?);
                }
                let tuple_type = DataType::Tuple {
                    elements: element_types,
                };
                *data_type = tuple_type.clone();
                Ok(tuple_type)
            }
            Expression::Index {
                target,
                index,
                data_type,
            } => {
                let target_type = self.check_expression(target)?;
                // Indexing auto-derefs references, mirroring member access:
                // `v[i]` on `&vec[T]`/`&mut vec[T]` reaches the vector itself.
                let target_type = match target_type {
                    DataType::Ref { inner } | DataType::RefMut { inner }
                        if matches!(
                            inner.as_ref(),
                            DataType::Array { .. }
                                | DataType::Slice { .. }
                                | DataType::Vector { .. }
                                | DataType::List
                                | DataType::Map { .. }
                                | DataType::Dict
                        ) =>
                    {
                        *inner
                    }
                    other => other,
                };
                let index_type = self.check_expression(index)?;

                if !Self::is_numeric(&index_type)
                    && !matches!(target_type, DataType::Dict | DataType::Map { .. })
                    && index_type != DataType::Unknown
                {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Index must be numeric for {:?}, got {:?}",
                            target_type, index_type
                        ),
                    ));
                }

                let resolved = match target_type {
                    DataType::Array { element_type, .. } | DataType::Slice { element_type } => {
                        *element_type
                    }
                    DataType::Str => DataType::Str,
                    DataType::Vector { element_type, .. } => *element_type,
                    DataType::List | DataType::Tuple { .. } | DataType::Dict => DataType::Anything,
                    DataType::Map { value_type, .. } => *value_type,
                    // A raw pointer has no element type of its own, so a slot
                    // is one machine word. This is what makes `p[i]` usable in
                    // a freestanding build, where no collection type exists to
                    // carry an element type, and it matches the 8-byte default
                    // the rest of the backend already assumes for `ptr`.
                    DataType::Pointer(_) => DataType::I64,
                    DataType::Unknown => DataType::Unknown,
                    other => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!("Type {:?} is not indexable", other),
                        ));
                    }
                };

                *data_type = resolved.clone();
                Ok(resolved)
            }
            Expression::MemberAccess {
                target,
                member,
                data_type,
            } => {
                let target_type = self.check_expression(target)?;
                // Auto-deref: `x.field` on `&T`/`&mut T` resolves through the
                // reference to the underlying struct, same as a value target.
                let target_type = match &target_type {
                    DataType::Ref { inner } | DataType::RefMut { inner } => (**inner).clone(),
                    other => other.clone(),
                };
                if let DataType::Tuple { elements } = &target_type {
                    // A tuple field is positional: `.0`, `.1`. The index is
                    // written, not a name, and it must pick an existing field.
                    let index: usize = member.parse().map_err(|_| {
                        type_error_at_span(
                            self.current_span,
                            format!(
                                "Tuple field must be a number, got '.{}'",
                                member
                            ),
                        )
                    })?;
                    if let Some(element_type) = elements.get(index) {
                        *data_type = element_type.clone();
                        return Ok(element_type.clone());
                    }
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Tuple of {} element(s) has no field '.{}'",
                            elements.len(),
                            index
                        ),
                    ));
                }
                if target_type.is_struct_like() {
                    if let Some(struct_name) = self
                        .struct_name_for_expr(target)
                        .or_else(|| target_type.struct_name().map(ToOwned::to_owned))
                    {
                        let (base_name, type_args) = Self::split_nominal_type_args(&struct_name);
                        if let Some(class_sig) = self.classes.get(base_name) {
                            let bindings = self.bindings_for_nominal_type_args(
                                &class_sig.type_params,
                                &type_args,
                            )?;
                            // The field may belong to the type or to the
                            // parent it extends: the visibility is the one
                            // of the type that declares it.
                            let mut found: Option<(
                                crate::compiler::typeck::ClassFieldSig,
                                Option<String>,
                            )> = None;
                            if let Some(field) = class_sig.fields.iter().find(|f| f.name == *member) {
                                found = Some((field.clone(), class_sig.origin.clone()));
                            } else if let Some(parent_name) = class_sig.parent.as_ref()
                                && let Some(parent_sig) = self.classes.get(parent_name)
                                && let Some(field) =
                                    parent_sig.fields.iter().find(|f| f.name == *member)
                            {
                                found = Some((field.clone(), parent_sig.origin.clone()));
                            }
                            if let Some((field, origin)) = found {
                                // A private field is seen from the module that
                                // declares the type only.
                                self.check_field_visibility(
                                    base_name,
                                    member,
                                    field.visibility,
                                    origin.as_deref(),
                                )?;
                                let resolved_field =
                                    self.substitute_generics(&field.data_type, &bindings);
                                if *data_type == DataType::Unknown {
                                    *data_type = resolved_field.clone();
                                    return Ok(resolved_field);
                                }
                                return Ok((*data_type).clone());
                            }
                        }
                        if let Some(fn_sig) =
                            self.functions.get(&format!("{}.{}", struct_name, member))
                        {
                            *data_type = fn_sig.return_type.clone();
                            return Ok(fn_sig.return_type.clone());
                        }
                        return Err(type_error_at_span(
                            self.current_span,
                            format!(
                                "Struct '{}' has no field or method '{}'",
                                struct_name, member
                            ),
                        ));
                    }
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Cannot resolve concrete struct type for member access '.{}'",
                            member
                        ),
                    ));
                }
                if matches!(target_type, DataType::Anything) {
                    *data_type = DataType::Anything;
                    return Ok(DataType::Anything);
                }
                if matches!(target_type, DataType::Unknown) {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Cannot access member '{}' on unknown type - type not determined",
                            member
                        ),
                    ));
                }
                Err(type_error_at_span(
                    self.current_span,
                    format!("Type {:?} has no member '{}'", target_type, member),
                ))
            }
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
                let instantiated_name =
                    crate::types::generics::canonical_instantiation_name(enum_name);
                *enum_name = instantiated_name.clone();
                *data_type = DataType::EnumNamed(instantiated_name.clone());
                Ok(DataType::EnumNamed(instantiated_name))
            }
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                data_type,
                ..
            } => {
                let typed_name = format!("{}.{}", enum_name, variant_name);
                let full_name = Self::canonical_enum_variant_name(&typed_name);
                let variant_sig = self.enum_variants.get(&full_name).cloned().ok_or_else(|| {
                    type_error_at_span(
                        self.current_span,
                        format!("Unknown enum variant '{}'", typed_name),
                    )
                })?;
                // The instantiation carries the concrete types of the enum's
                // parameters (`Opt[i64]` binds `T -> i64`), so the payloads are
                // checked against the instantiated types, not the declared
                // generic ones.
                let (_, mut call_type_args) = Self::split_nominal_type_args(enum_name);
                let enum_base = full_name
                    .split_once('.')
                    .map(|(base, _)| base)
                    .unwrap_or(full_name.as_str())
                    .to_string();
                // An omitted type argument list is inferred from the payloads,
                // mirroring `Opt.Some(42)` in the enum reference.
                if call_type_args.is_empty()
                    && !variant_sig.type_params.is_empty()
                    && payloads.len() == variant_sig.payload_types.len()
                    && payloads
                        .iter()
                        .all(|payload| !matches!(payload, Expression::NamedArg { .. }))
                {
                    let mut arg_types = Vec::with_capacity(payloads.len());
                    for payload in payloads.iter_mut() {
                        arg_types.push(self.check_expression(payload)?);
                    }
                    let mut inferred = HashMap::new();
                    for (payload_type, arg_type) in
                        variant_sig.payload_types.iter().zip(arg_types.iter())
                    {
                        self.infer_generic_from_pair(payload_type, arg_type, &mut inferred)?;
                    }
                    if variant_sig
                        .type_params
                        .iter()
                        .all(|param| inferred.contains_key(param))
                    {
                        call_type_args = variant_sig
                            .type_params
                            .iter()
                            .map(|param| inferred[param].clone())
                            .collect();
                    }
                }
                let bindings =
                    self.bindings_for_nominal_type_args(&variant_sig.type_params, &call_type_args)?;
                self.validate_nominal_generic_bounds(
                    &enum_base,
                    &variant_sig.type_param_bounds,
                    &bindings,
                )?;
                self.normalize_enum_variant_payloads(
                    &typed_name,
                    &variant_sig,
                    &bindings,
                    payloads,
                )?;
                let instantiated_name = if call_type_args.is_empty() {
                    enum_name.clone()
                } else {
                    crate::types::generics::instantiation_name(&enum_base, &call_type_args)
                };
                *enum_name = instantiated_name.clone();
                *data_type = DataType::EnumNamed(instantiated_name.clone());
                Ok(DataType::EnumNamed(instantiated_name))
            }
            Expression::Closure {
                params,
                body,
                return_type,
                capture,
                capture_modes,
            } => {
                self.push_scope();

                self.resolve_closure_captures(body, params, capture, capture_modes)?;

                for (name, data_type) in capture.iter() {
                    self.insert_var(name.clone(), data_type.clone(), true);
                }

                for (name, ptype) in params.iter() {
                    self.insert_var(name.clone(), ptype.clone(), true);
                }

                self.return_type_stack.push(return_type.clone());
                self.check_statements(body)?;
                let inferred_return = self.return_type_stack.pop().unwrap_or(DataType::Unknown);

                if *return_type == DataType::Unknown {
                    *return_type = inferred_return;
                }

                self.pop_scope();
                Ok(DataType::Closure {
                    params: params.iter().map(|(_, t)| t.clone()).collect(),
                    return_type: Box::new(return_type.clone()),
                })
            }
            Expression::Catch { body, data_type } => {
                // The body of a `catch` is a block of the enclosing function.
                // It sees the bindings around it and may assign to them, so
                // it is checked in a scope of its own that sits on top of the
                // one around it.
                self.push_scope();
                self.check_statements(body)?;
                self.pop_scope();
                // The answer is a `maybe[str]`: `None` when the body finished
                // on its own, `Some(message)` when a panic was caught.
                let result = DataType::Maybe {
                    inner: Box::new(DataType::Str),
                };
                *data_type = result.clone();
                Ok(result)
            }
            Expression::Reference {
                expr,
                is_mutable,
                data_type,
                referenced_type,
            } => {
                let target_type = self.check_expression(expr)?;
                let target_is_mutable = self.reference_target_is_mutable(expr);
                if *is_mutable && !target_is_mutable {
                    return Err(type_error_at_span(
                        self.current_span,
                        "Cannot take mutable reference from immutable target".to_string(),
                    ));
                }
                *is_mutable = target_is_mutable;
                *referenced_type = target_type.clone();
                *data_type = if target_is_mutable {
                    DataType::RefMut {
                        inner: Box::new(target_type.clone()),
                    }
                } else {
                    DataType::Ref {
                        inner: Box::new(target_type.clone()),
                    }
                };
                Ok(data_type.clone())
            }
            Expression::Dereference { expr, data_type } => {
                let inner = self.check_expression(expr)?;
                let resolved = match inner {
                    DataType::Ref { .. } | DataType::RefMut { .. } => self
                        .referenced_type_for_expr(expr)
                        .unwrap_or(DataType::Unknown),
                    DataType::Box { inner } => *inner,
                    DataType::Unknown => DataType::Unknown,
                    other => {
                        return Err(type_error_at_span(
                            self.current_span,
                            format!("Cannot dereference non-reference type {:?}", other),
                        ));
                    }
                };
                *data_type = resolved.clone();
                Ok(resolved)
            }
            Expression::Box { value, data_type } => {
                let inner = self.check_expression(value)?;
                let result = DataType::Box {
                    inner: Box::new(inner),
                };
                *data_type = result.clone();
                Ok(result)
            }
            Expression::Pipeline {
                input,
                stage,
                safe,
                data_type,
            } => {
                let input_type = self.check_expression(input)?;
                let resolved = if let Expression::Closure {
                    params,
                    body,
                    return_type,
                    capture,
                    capture_modes,
                } = stage.as_mut()
                {
                    let elem_type = self.pipeline_input_element_type(&input_type);
                    self.push_scope();
                    self.resolve_closure_captures(body, params, capture, capture_modes)?;
                    for (name, data_type) in capture.iter() {
                        self.insert_var(name.clone(), data_type.clone(), true);
                    }
                    if let Some((_, ptype)) = params.first_mut()
                        && *ptype == DataType::Unknown
                    {
                        *ptype = elem_type.clone();
                    }
                    for (name, ptype) in params.iter() {
                        self.insert_var(name.clone(), ptype.clone(), true);
                    }
                    self.return_type_stack.push(return_type.clone());
                    self.check_statements(body)?;
                    if !statements_contain_explicit_return(body)
                        && let Some(expr) = implicit_return_expression_mut(body)
                    {
                        let tail_type = self.check_expression(expr)?;
                        if let Some(current) = self.return_type_stack.last_mut() {
                            *current = Self::unify_types(current, &tail_type)?;
                        }
                    }
                    let inferred_return = self.return_type_stack.pop().unwrap_or(DataType::Unknown);
                    if *return_type == DataType::Unknown {
                        if inferred_return == DataType::Unknown {
                            return Err(type_error_at_span(self.current_span,
                                "Pipeline stage return type cannot be inferred - closure must return a value".to_string(),
                            ));
                        }
                        *return_type = inferred_return.clone();
                    }
                    self.pop_scope();
                    DataType::Vector {
                        element_type: Box::new(if *return_type == DataType::Unknown {
                            return Err(type_error_at_span(self.current_span,
                                    "Cannot determine pipeline output element type - specify return type in closure".to_string(),
                                ));
                        } else {
                            return_type.clone()
                        }),
                        dynamic: true,
                    }
                } else if let Some(stage_type) =
                    self.resolve_pipeline_stage_type(stage.as_mut(), &input_type)?
                {
                    stage_type
                } else {
                    let stage_check = self.check_expression(stage)?;
                    if stage_check == DataType::Unknown {
                        return Err(type_error_at_span(
                            self.current_span,
                            "Pipeline stage has unknown type - cannot infer output type"
                                .to_string(),
                        ));
                    }
                    stage_check
                };
                // The safe pipeline (`value =>? stage`) runs the stage and then
                // unwraps its outcome: the stage has to hand back a `result` or
                // a `maybe`, and the pipeline carries the value it carries.
                let resolved = if *safe {
                    match &resolved {
                        DataType::Result { ok, .. } => *ok.clone(),
                        DataType::Maybe { inner } => *inner.clone(),
                        other => {
                            return Err(type_error_at_span(
                                self.current_span,
                                format!(
                                    "Safe pipeline stage must return a result or a maybe, got {:?}",
                                    other
                                ),
                            ));
                        }
                    }
                } else {
                    resolved
                };
                if *data_type == DataType::Unknown {
                    *data_type = resolved.clone();
                } else if resolved != DataType::Unknown && !self.is_assignable(data_type, &resolved)
                {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Pipeline type mismatch: expected {:?}, got {:?}",
                            data_type, resolved
                        ),
                    ));
                }
                Ok(data_type.clone())
            }
            Expression::Try { expr, data_type } => {
                let inner_type = self.check_expression(expr)?;
                let resolved = match inner_type {
                    DataType::Result { ok, .. } => *ok,
                    DataType::Maybe { inner } => *inner,
                    _ => {
                        return Err(type_error_at_span(
                            self.current_span,
                            "'?' operator requires a result[T, E] or maybe[T] type".to_string(),
                        ));
                    }
                };
                if let Some(current_return) = self.return_type_stack.last()
                    && !matches!(
                        current_return,
                        DataType::Result { .. } | DataType::Maybe { .. }
                    )
                {
                    return Err(type_error_at_span(
                        self.current_span,
                        "'?' operator can only be used in a function that returns result[T, E] or maybe[T]"
                            .to_string(),
                    ));
                }
                if *data_type == DataType::Unknown {
                    *data_type = resolved.clone();
                }
                Ok(data_type.clone())
            }
            Expression::Match {
                value,
                cases,
                default,
                data_type,
            } => {
                let value_type = self.check_expression(value)?;
                self.validate_match_expr_coverage(&value_type, cases, default)?;
                let mut resolved_type = DataType::Unknown;
                for (case_expr, case_body) in cases.iter_mut() {
                    self.push_scope();

                    // The names of the pattern are bound before the pattern
                    // and its guard are checked: a guard may read the names
                    // the pattern introduces.
                    self.insert_match_pattern_bindings(case_expr, &value_type);

                    let _ = self.check_match_pattern(case_expr, &value_type)?;
                    self.check_match_guards(case_expr)?;

                    let case_type = self.check_expression(case_body)?;
                    self.pop_scope();
                    resolved_type = Self::unify_types(&resolved_type, &case_type)?;
                }

                let is_implicit_default = matches!(
                    default.as_ref(),
                    Expression::Literal {
                        lit: Literal::None,
                        ..
                    }
                );
                if !is_implicit_default {
                    let default_type = self.check_expression(default)?;
                    resolved_type = Self::unify_types(&resolved_type, &default_type)?;
                }

                if *data_type == DataType::Unknown {
                    *data_type = resolved_type.clone();
                } else if resolved_type != DataType::Unknown
                    && !self.is_assignable(data_type, &resolved_type)
                {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "Match expression type mismatch: expected {:?}, got {:?}",
                            data_type, resolved_type
                        ),
                    ));
                }
                Ok(data_type.clone())
            }
            Expression::Ok { value, data_type } => {
                let val_type = self.check_expression(value)?;
                let resolved = DataType::Result {
                    ok: Box::new(val_type),
                    err: Box::new(DataType::Str),
                };
                if *data_type == DataType::Unknown {
                    *data_type = resolved.clone();
                }
                Ok(data_type.clone())
            }
            Expression::Err { value, data_type } => {
                let val_type = self.check_expression(value)?;
                let resolved = DataType::Result {
                    ok: Box::new(DataType::Unknown),
                    err: Box::new(val_type),
                };
                if *data_type == DataType::Unknown {
                    *data_type = resolved.clone();
                }
                Ok(data_type.clone())
            }
            Expression::Some { value, data_type } => {
                let val_type = self.check_expression(value)?;
                let resolved = DataType::Maybe {
                    inner: Box::new(val_type),
                };
                if *data_type == DataType::Unknown {
                    *data_type = resolved.clone();
                }
                Ok(data_type.clone())
            }
        }
    }
}
