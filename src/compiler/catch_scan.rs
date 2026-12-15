// Where the program uses `catch`.
//
// A build that aborts on a panic has no catcher: the process stops where the
// panic happened, and a `catch` could never answer. The build says so
// instead of compiling a `catch` that cannot work.
//
// The scan walks the tree of the program looking for the expression. It is a
// plain walk — the type of the expression does not matter, only that it is
// there.

use crate::compiler::location::{expression_location, statement_location};
use crate::parser::ast::{AssignmentTarget, Expression, Statement};
use crate::parser::Program;

/// The place of the first `catch` of the program, if there is one.
///
/// The place is a line and a column, the way the diagnostics carry it.
pub fn find_first_catch(program: &Program) -> Option<(usize, usize)> {
    for statement in &program.statements {
        if let Some(place) = find_catch_in_statement(statement) {
            return Some(place);
        }
    }
    None
}

fn find_catch_in_statement(statement: &Statement) -> Option<(usize, usize)> {
    match statement {
        Statement::Let { value, .. } => value.as_ref().and_then(find_catch_in_expression),
        Statement::LetTuple { value, .. } => find_catch_in_expression(value),
        Statement::Assignment { target, value, .. } => {
            find_catch_in_expression(&target.as_expression())
                .or_else(|| find_catch_in_expression(value))
        }
        Statement::Return(value) => value.as_ref().and_then(find_catch_in_expression),
        Statement::If {
            condition,
            then_branch,
            else_branch,
        } => find_catch_in_expression(condition)
            .or_else(|| find_catch_in_statements(then_branch))
            .or_else(|| {
                else_branch
                    .as_ref()
                    .and_then(|body| find_catch_in_statements(body))
            }),
        Statement::While { condition, body } => find_catch_in_expression(condition)
            .or_else(|| find_catch_in_statements(body)),
        Statement::For {
            iterable, body, ..
        }
        | Statement::Find {
            iterable, body, ..
        } => find_catch_in_expression(iterable)
            .or_else(|| find_catch_in_statements(body)),
        Statement::Match {
            value,
            cases,
            default,
        } => find_catch_in_expression(value)
            .or_else(|| {
                cases.iter().find_map(|(pattern, body)| {
                    find_catch_in_expression(pattern)
                        .or_else(|| find_catch_in_statements(body))
                })
            })
            .or_else(|| find_catch_in_statements(default)),
        Statement::Expression(expr) => find_catch_in_expression(expr),
        Statement::Function { body, .. } | Statement::Unsafe { body, .. } => {
            find_catch_in_statements(body)
        }
        Statement::Impl { methods, .. } => find_catch_in_statements(methods),
        Statement::Drop { value } | Statement::Move { value, .. } => find_catch_in_expression(value),
        Statement::New { value, .. } | Statement::Own { value, .. } => {
            value.as_ref().and_then(find_catch_in_expression)
        }
        Statement::Asm { instructions } => instructions
            .iter()
            .find_map(|(_, expr)| find_catch_in_expression(expr)),
        Statement::Type { fields, .. } => find_catch_in_statements(fields),
        _ => None,
    }
}

fn find_catch_in_statements(statements: &[Statement]) -> Option<(usize, usize)> {
    statements
        .iter()
        .find_map(find_catch_in_statement)
}

fn find_catch_in_expression(expression: &Expression) -> Option<(usize, usize)> {
    match expression {
        Expression::Catch { body, .. } => {
            let place = expression_location(expression);
            let place = if place.is_unknown() {
                body.first()
                    .map(statement_location)
                    .unwrap_or(place)
            } else {
                place
            };
            let _ = body;
            Some((place.line, place.column))
        }
        Expression::Ascription { expr, .. } => find_catch_in_expression(expr),
        Expression::BinaryOp { left, right, .. } => find_catch_in_expression(left)
            .or_else(|| find_catch_in_expression(right)),
        Expression::UnaryOp { operand, .. } => find_catch_in_expression(operand),
        Expression::NamedArg { value, .. } => find_catch_in_expression(value),
        Expression::Call { args, .. }
        | Expression::List { elements: args, .. }
        | Expression::Tuple { elements: args, .. } => {
            args.iter().find_map(find_catch_in_expression)
        }
        Expression::Dict { entries, .. } => entries.iter().find_map(|(key, value)| {
            find_catch_in_expression(key).or_else(|| find_catch_in_expression(value))
        }),
        Expression::Index { target, index, .. } => find_catch_in_expression(target)
            .or_else(|| find_catch_in_expression(index)),
        Expression::MemberAccess { target, .. }
        | Expression::Dereference { expr: target, .. }
        | Expression::Reference { expr: target, .. }
        | Expression::Box { value: target, .. } => find_catch_in_expression(target),
        Expression::Closure { body, .. } => find_catch_in_statements(body),
        Expression::Pipeline { input, stage, .. } => find_catch_in_expression(input)
            .or_else(|| find_catch_in_expression(stage)),
        Expression::Try { expr, .. } => find_catch_in_expression(expr),
        Expression::Ok { value, .. }
        | Expression::Err { value, .. }
        | Expression::Some { value, .. } => find_catch_in_expression(value),
        Expression::Match {
            value,
            cases,
            default,
            ..
        } => find_catch_in_expression(value)
            .or_else(|| {
                cases.iter().find_map(|(pattern, result)| {
                    find_catch_in_expression(pattern)
                        .or_else(|| find_catch_in_expression(result))
                })
            })
            .or_else(|| find_catch_in_expression(default)),
        Expression::EnumVariant { payloads, .. } => {
            payloads.iter().find_map(find_catch_in_expression)
        }
        Expression::UseMacro { inner } | Expression::MacroCall { inner } => {
            find_catch_in_expression(inner)
        }
        Expression::Literal { .. }
        | Expression::Identifier(_)
        | Expression::EnumVariantPath { .. } => None,
    }
}

/// The target of an assignment, as an expression.
///
/// The scan only needs to know whether an expression holds a `catch`, and the
/// target of an assignment is one of the places an expression can be.
#[allow(dead_code)]
fn target_as_expression(target: &AssignmentTarget) -> Expression {
    target.as_expression()
}
