//! The type checking of the thread built-ins.
//!
//! `thread::spawn` and `thread::join` are compiler built-ins: the machine
//! wants a plain function pointer, and a Mire closure is a function pointer
//! together with an environment the compiler allocates. The compiler is the
//! one that can put the two together, so the call is not a call to a function
//! of the standard library.
//!
//! The body of a thread is a closure with no parameters. It answers an
//! `i64`, because that is the value `thread::join` hands back: the thread
//! returns a number, and the join reads it.

use super::typeck_type_parsing::data_type_name_for_diag;
use super::*;
use crate::error::type_error_at_span;

impl TypeChecker {
    /// Check `thread::spawn(body)`.
    ///
    /// The body is a closure written inline, or a function of the program used
    /// as a value. Both are checked the same way: no parameters, and an `i64`
    /// to answer.
    pub(super) fn check_thread_spawn(
        &mut self,
        args: &mut [Expression],
        data_type: &mut DataType,
    ) -> Result<DataType> {
        if args.len() != 1 {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "thread::spawn expects 1 argument, got {}",
                    args.len()
                ),
            ));
        }
        match &mut args[0] {
            Expression::Closure { .. } => {
                let returned = self.check_closure_with_expected_params(
                    &mut args[0],
                    &[],
                    "thread::spawn",
                )?;
                self.check_thread_body_return(returned)?;
            }
            Expression::Identifier(ident) => {
                let signature = self
                    .lookup_function_signature(&ident.name)
                    .or_else(|| self.lookup_function_value_signature(&ident.name));
                let Some(signature) = signature else {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "thread::spawn expects a closure or a function, got '{}'",
                            ident.name
                        ),
                    ));
                };
                if !signature.params.is_empty() {
                    return Err(type_error_at_span(
                        self.current_span,
                        format!(
                            "thread::spawn expects a body with no parameters, got {}",
                            signature.params.len()
                        ),
                    ));
                }
                self.check_thread_body_return(signature.return_type.clone())?;
                ident.data_type = DataType::Closure {
                    params: Vec::new(),
                    return_type: Box::new(DataType::I64),
                };
            }
            _ => {
                return Err(type_error_at_span(
                    self.current_span,
                    "thread::spawn expects a closure or a function".to_string(),
                ));
            }
        }
        *data_type = DataType::I64;
        Ok(DataType::I64)
    }

    /// The body of a thread answers a number.
    ///
    /// A body that answers nothing is refused too: the thread's answer is
    /// what the join hands back, and a thread that answers nothing has no
    /// answer to hand back.
    fn check_thread_body_return(&self, returned: DataType) -> Result<()> {
        if returned == DataType::Unknown || returned == DataType::I64 {
            return Ok(());
        }
        Err(type_error_at_span(
            self.current_span,
            format!(
                "thread::spawn expects a body that returns i64, got {}",
                data_type_name_for_diag(&returned)
            ),
        ))
    }

    /// Check `thread::join(tid)`.
    ///
    /// The answer is the number the thread returned, or -1 when the thread
    /// could not be joined.
    pub(super) fn check_thread_join(
        &mut self,
        args: &mut [Expression],
        data_type: &mut DataType,
    ) -> Result<DataType> {
        if args.len() != 1 {
            return Err(type_error_at_span(
                self.current_span,
                format!("thread::join expects 1 argument, got {}", args.len()),
            ));
        }
        let tid = self.check_expression(&mut args[0])?;
        if !matches!(
            tid,
            DataType::I64 | DataType::Unknown | DataType::Anything
        ) {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "thread::join expects a thread id, got {}",
                    data_type_name_for_diag(&tid)
                ),
            ));
        }
        *data_type = DataType::I64;
        Ok(DataType::I64)
    }
}
