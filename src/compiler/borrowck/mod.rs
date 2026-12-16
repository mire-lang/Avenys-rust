use std::collections::HashMap;
use std::path::PathBuf;

use crate::compiler::AnalysisSelection;
use crate::compiler::location;
use crate::compiler::semantic::{BindingInfo, BindingKind, FunctionInfo, SemanticModel};
use crate::error::mss::MssError;
use crate::error::{ErrorKind, MireError, Result};
use crate::incremental::analysis_unit_key;
use crate::parser::ast::{AssignmentTarget, DataType, Expression, Program, QueryOp, Statement};
mod borrowck_expressions;
mod helpers;
mod state;
use self::helpers::{
    assignment_binding_target, implicit_return_expression, statements_contain_explicit_return,
};

pub fn check_program(program: &Program, semantic_model: &SemanticModel) -> Result<()> {
    let mut checker = BorrowChecker::new(semantic_model);
    checker.check_top_level_statements(&program.statements)
}

pub fn check_program_with_origins(
    program: &Program,
    semantic_model: &SemanticModel,
    statement_origins: &[PathBuf],
    sources: &HashMap<PathBuf, String>,
) -> Result<()> {
    check_program_partial_with_origins(
        program,
        semantic_model,
        statement_origins,
        sources,
        &AnalysisSelection::full(program),
    )
}

pub fn check_program_partial_with_origins(
    program: &Program,
    semantic_model: &SemanticModel,
    statement_origins: &[PathBuf],
    sources: &HashMap<PathBuf, String>,
    selection: &AnalysisSelection,
) -> Result<()> {
    let mut checker = BorrowChecker::new(semantic_model);
    checker.statement_origins = statement_origins
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    checker.sources_by_filename = sources
        .iter()
        .map(|(path, source)| (path.display().to_string(), source.clone()))
        .collect();
    checker.nested_statement_masks = selection.nested_statement_masks.clone();
    checker.check_selected_top_level_statements(&program.statements, &selection.statement_mask)
}

#[derive(Debug, Clone, Default)]
struct BindingState {
    is_moved: bool,
    /// The binding holds a `box[T]`. Leaving the scope releases it, so the
    /// automatic drop glue has to check that nothing borrowed it first — the
    /// same check an explicit `drop::` makes (E0011).
    is_box: bool,
    immutable_borrows: usize,
    mutable_borrow: bool,
    ref_targets: Vec<ReferenceBinding>,
}

#[derive(Debug, Clone)]
struct ReferenceBinding {
    target: String,
    is_mutable: bool,
}

struct BorrowChecker<'a> {
    semantic_model: &'a SemanticModel,
    scopes: Vec<HashMap<String, BindingState>>,
    unsafe_depth: usize,
    function_stack: Vec<FunctionContext>,
    impl_owner_stack: Vec<String>,
    statement_origins: Vec<String>,
    sources_by_filename: HashMap<String, String>,
    current_filename: Option<String>,
    current_span: crate::error::Span,
    current_top_level_index: Option<usize>,
    current_top_level_key: Option<String>,
    nested_statement_masks: HashMap<String, Vec<bool>>,
    temporary_borrows: Vec<ReferenceBinding>,
}

#[derive(Debug, Clone)]
struct FunctionContext {
    scope_id: usize,
}

impl<'a> BorrowChecker<'a> {
    fn new(semantic_model: &'a SemanticModel) -> Self {
        Self {
            semantic_model,
            scopes: vec![HashMap::new()],
            unsafe_depth: 0,
            function_stack: Vec::new(),
            impl_owner_stack: Vec::new(),
            statement_origins: Vec::new(),
            sources_by_filename: HashMap::new(),
            current_filename: None,
            current_span: crate::error::Span::new(1, 1),
            current_top_level_index: None,
            current_top_level_key: None,
            nested_statement_masks: HashMap::new(),
            temporary_borrows: Vec::new(),
        }
    }

    fn check_top_level_statements(&mut self, statements: &[Statement]) -> Result<()> {
        for (index, statement) in statements.iter().enumerate() {
            self.current_filename = self.statement_origins.get(index).cloned();
            self.current_top_level_index = Some(index);
            self.current_top_level_key = Some(analysis_unit_key(statement));
            self.check_statement(statement)
                .map_err(|err| self.attach_current_context(err))?;
        }
        self.current_top_level_index = None;
        self.current_top_level_key = None;
        Ok(())
    }

    fn check_selected_top_level_statements(
        &mut self,
        statements: &[Statement],
        statement_mask: &[bool],
    ) -> Result<()> {
        if statement_mask.len() != statements.len() {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!(
                    "Borrow check mask length mismatch: expected {}, got {}",
                    statements.len(),
                    statement_mask.len()
                ),
            }));
        }

        for (index, (statement, should_check)) in statements
            .iter()
            .zip(statement_mask.iter().copied())
            .enumerate()
        {
            if !should_check {
                continue;
            }

            self.current_filename = self.statement_origins.get(index).cloned();
            self.current_top_level_index = Some(index);
            self.current_top_level_key = Some(analysis_unit_key(statement));
            self.check_statement(statement)
                .map_err(|err| self.attach_current_context(err))?;
        }
        self.current_top_level_index = None;
        self.current_top_level_key = None;
        Ok(())
    }

    fn current_nested_statement_mask(&self) -> Option<&[bool]> {
        self.current_top_level_key
            .as_ref()
            .and_then(|key| self.nested_statement_masks.get(key).map(Vec::as_slice))
    }

    fn attach_current_context(&self, err: MireError) -> MireError {
        let err = if err.filename().is_none() {
            if let Some(filename) = &self.current_filename {
                err.with_filename(filename.clone())
            } else {
                err
            }
        } else {
            err
        };

        if err.source().is_none()
            && let Some(filename) = err.filename()
            && let Some(source) = self.sources_by_filename.get(filename)
        {
            return err.with_source(source.clone());
        }

        err
    }

    fn check_statements(&mut self, statements: &[Statement]) -> Result<()> {
        for statement in statements {
            self.check_statement(statement)?;
        }
        Ok(())
    }

    fn check_statement(&mut self, statement: &Statement) -> Result<()> {
        let loc = Self::statement_location(statement);
        self.current_span = loc;
        let result = self.check_statement_inner(statement);

        let temps = std::mem::take(&mut self.temporary_borrows);
        for temp in temps {
            self.release_borrow(&temp.target, temp.is_mutable);
        }

        result
    }

    fn check_statement_inner(&mut self, statement: &Statement) -> Result<()> {
        match statement {
            Statement::Let {
                name,
                data_type,
                value,
                ..
            } => {
                if let Some(value) = value {
                    self.check_expression(value)?;
                    // A value with a single owner is moved into the new
                    // binding: the old binding does not own it any more.
                    self.mark_moved_source(value, data_type)?;
                }
                let mut state = BindingState::default();
                state.is_box = Self::binding_holds_box(data_type, value.as_ref());
                if let Some(value) = value {
                    let targets = self.collect_ref_targets(value);
                    for target in &targets {
                        self.register_borrow(&target.target, target.is_mutable)?;
                    }
                    state.ref_targets = targets.clone();
                    self.promote_temporary_borrows(&targets);
                }
                self.insert_binding(name.clone(), state);
            }
            Statement::LetTuple { names, value, .. } => {
                self.check_expression(value)?;
                for name in names {
                    self.insert_binding(name.clone(), BindingState::default());
                }
            }
            Statement::Assignment { target, value, .. } => {
                // A store through a pointer (`*p = v`) modifies the pointee,
                // not the binding that holds the address. Treating it as a
                // rebinding of `*p` looked up a binding literally named `*p`,
                // which never exists, so a legal store failed with a bogus
                // "use after move". Check the pointer expression as the read it
                // is, and leave the binding untouched.
                if let AssignmentTarget::Dereference { target } = target {
                    self.check_expression(target)?;
                    self.check_expression(value)?;
                } else {
                    let binding_target = assignment_binding_target(target);
                    self.ensure_can_write(&binding_target)?;
                    if let AssignmentTarget::Index { target, index } = target {
                        self.check_expression(target)?;
                        self.check_expression(index)?;
                    }
                    self.check_expression(value)?;
                    // A value with a single owner is moved into the binding
                    // it is stored in: the binding it came from does not own
                    // it any more. `set w = v` moves `v` when `v` holds a
                    // vector, a map or a box.
                    let target_type = self
                        .semantic_binding(&binding_target)
                        .map(|binding| binding.data_type.clone())
                        .unwrap_or(DataType::Unknown);
                    if !matches!(target, AssignmentTarget::Variable(name) if name == &binding_target)
                    {
                        self.mark_moved_source(value, &target_type)?;
                    }
                    if matches!(target, AssignmentTarget::Variable(name) if name == &binding_target)
                    {
                        let targets = self.collect_ref_targets(value);
                        self.rebind_reference_targets(&binding_target, targets.clone())?;
                        self.promote_temporary_borrows(&targets);
                    }
                    if let Some(state) = self.lookup_binding_mut(&binding_target) {
                        state.is_moved = false;
                        // The binding now holds whatever was assigned. A box
                        // that is replaced by a plain value stops being one,
                        // and a plain value that becomes a box starts being
                        // released when the scope ends.
                        state.is_box = Self::binding_holds_box(&DataType::Unknown, Some(value));
                    }
                }
            }
            Statement::Function {
                name, params, body, ..
            } => {
                let scope_id = self
                    .current_function_scope_id(name)
                    .unwrap_or_else(|| self.current_scope_depth() + 1);
                self.push_scope();
                self.function_stack.push(FunctionContext { scope_id });
                for (name, param_type) in params {
                    let mut state = BindingState::default();
                    state.is_box = Self::binding_holds_box(param_type, None);
                    self.insert_binding(name.clone(), state);
                }
                let result = self.check_statements(body);
                if result.is_ok()
                    && !statements_contain_explicit_return(body)
                    && let Some(expr) = implicit_return_expression(body)
                {
                    self.ensure_return_is_safe(expr)?;
                }
                self.function_stack.pop();
                // The original error, if there was one, is the one the
                // programmer has to fix: the scope exit only adds the drop
                // check on top of it.
                let scope_result = self.pop_scope();
                result?;
                scope_result?;
            }
            Statement::Return(expr) => {
                if let Some(expr) = expr {
                    self.check_expression(expr)?;
                    self.ensure_return_is_safe(expr)?;
                }
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expression(condition)?;

                let scopes_before = self.scopes.clone();

                self.push_scope();
                self.check_statements(then_branch)?;
                self.pop_scope()?;
                let scopes_after_then = self.scopes.clone();

                let scopes_after_else = if let Some(else_branch) = else_branch {
                    self.scopes = scopes_before.clone();
                    self.push_scope();
                    self.check_statements(else_branch)?;
                    self.pop_scope()?;
                    self.scopes.clone()
                } else {
                    scopes_before.clone()
                };

                self.scopes =
                    Self::merge_scopes(&scopes_before, &scopes_after_then, &scopes_after_else);
            }
            Statement::While { condition, body } => {
                let scopes_before = self.scopes.clone();

                // Pass 1
                self.check_expression(condition)?;
                self.push_scope();
                self.check_statements(body)?;
                self.pop_scope()?;

                let mut moved_vars = Vec::new();
                for (i, scope) in scopes_before.iter().enumerate() {
                    for (name, state) in scope {
                        if !state.is_moved && self.scopes[i][name].is_moved {
                            moved_vars.push(name.clone());
                        }
                    }
                }

                if !moved_vars.is_empty() {
                    self.scopes = scopes_before.clone();
                    for name in &moved_vars {
                        if let Some(state) = self.lookup_binding_mut(name) {
                            state.is_moved = true;
                        }
                    }
                    self.check_expression(condition)?;
                    self.push_scope();
                    self.check_statements(body)?;
                    self.pop_scope()?;
                }
            }
            Statement::For {
                variable,
                index,
                iterable,
                body,
            } => {
                self.check_expression(iterable)?;
                let scopes_before = self.scopes.clone();

                // Pass 1
                self.push_scope();
                self.insert_binding(variable.clone(), BindingState::default());
                if let Some(index_name) = index {
                    self.insert_binding(index_name.clone(), BindingState::default());
                }
                self.check_statements(body)?;
                self.pop_scope()?;

                let mut moved_vars = Vec::new();
                for (i, scope) in scopes_before.iter().enumerate() {
                    for (name, state) in scope {
                        if !state.is_moved && self.scopes[i][name].is_moved {
                            moved_vars.push(name.clone());
                        }
                    }
                }

                if !moved_vars.is_empty() {
                    self.scopes = scopes_before.clone();
                    for name in &moved_vars {
                        if let Some(state) = self.lookup_binding_mut(name) {
                            state.is_moved = true;
                        }
                    }
                    self.push_scope();
                    self.insert_binding(variable.clone(), BindingState::default());
                    if let Some(index_name) = index {
                        self.insert_binding(index_name.clone(), BindingState::default());
                    }
                    self.check_statements(body)?;
                    self.pop_scope()?;
                }
            }
            Statement::Find {
                variable,
                iterable,
                body,
            } => {
                self.check_expression(iterable)?;
                let scopes_before = self.scopes.clone();

                // Pass 1
                self.push_scope();
                self.insert_binding(variable.clone(), BindingState::default());
                self.check_statements(body)?;
                self.pop_scope()?;

                let mut moved_vars = Vec::new();
                for (i, scope) in scopes_before.iter().enumerate() {
                    for (name, state) in scope {
                        if !state.is_moved && self.scopes[i][name].is_moved {
                            moved_vars.push(name.clone());
                        }
                    }
                }

                if !moved_vars.is_empty() {
                    self.scopes = scopes_before.clone();
                    for name in &moved_vars {
                        if let Some(state) = self.lookup_binding_mut(name) {
                            state.is_moved = true;
                        }
                    }
                    self.push_scope();
                    self.insert_binding(variable.clone(), BindingState::default());
                    self.check_statements(body)?;
                    self.pop_scope()?;
                }
            }
            Statement::Expression(expr) => {
                self.check_expression(expr)?;
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                self.check_expression(value)?;

                let scopes_before = self.scopes.clone();
                let mut branch_scopes = Vec::new();
                for (case_expr, case_body) in cases {
                    self.scopes = scopes_before.clone();
                    self.push_scope();
                    self.insert_match_pattern_bindings(case_expr);
                    self.check_statements(case_body)?;
                    self.pop_scope()?;
                    branch_scopes.push(self.scopes.clone());
                }

                self.scopes = scopes_before.clone();
                self.push_scope();
                self.check_statements(default)?;
                self.pop_scope()?;
                branch_scopes.push(self.scopes.clone());

                self.scopes = Self::merge_multiple_scopes(&scopes_before, &branch_scopes);
            }
            Statement::Impl {
                type_name, methods, ..
            } => {
                self.impl_owner_stack.push(type_name.clone());
                let method_mask = self
                    .current_nested_statement_mask()
                    .map(|mask| mask.to_vec());
                for (method_index, method) in methods.iter().enumerate() {
                    if method_mask
                        .as_ref()
                        .and_then(|mask| mask.get(method_index))
                        .is_some_and(|should_check| !should_check)
                    {
                        continue;
                    }
                    self.check_statement(method)?;
                }
                self.impl_owner_stack.pop();
            }
            Statement::Type { fields, .. } => {
                self.check_statements(fields)?;
            }
            Statement::Skill { .. } => {}
            Statement::Unsafe { body, .. } => {
                self.unsafe_depth += 1;
                self.push_scope();
                let result = self.check_statements(body);
                let scope_result = self.pop_scope();
                self.unsafe_depth = self.unsafe_depth.saturating_sub(1);
                result?;
                scope_result?;
            }
            Statement::Asm { instructions } => {
                for (_, expr) in instructions {
                    self.check_expression(expr)?;
                }
            }
            Statement::Drop { value } => {
                self.check_expression(value)?;
                if let Some(name) = Self::identifier_name(value) {
                    self.ensure_can_drop(&name)?;
                    if let Some(state) = self.lookup_binding_mut(&name) {
                        state.is_moved = true;
                    }
                }
            }
            Statement::New { value, .. } | Statement::Own { value, .. } => {
                if let Some(value) = value {
                    self.check_expression(value)?;
                }
            }
            Statement::Move { target, value } => {
                self.check_expression(value)?;
                if let Some(source) = Self::identifier_name(value) {
                    self.ensure_can_move(&source)?;
                    if let Some(state) = self.lookup_binding_mut(&source) {
                        state.is_moved = true;
                    }
                }
                let mut state = BindingState::default();
                state.is_box = Self::binding_holds_box(&DataType::Unknown, Some(value));
                self.insert_binding(target.clone(), state);
            }
            Statement::Query { bindings, ops, .. } => {
                self.push_scope();
                for binding in bindings {
                    self.insert_binding(binding.target.clone(), BindingState::default());
                    self.insert_binding(binding.alias.clone(), BindingState::default());
                }
                for op in ops {
                    self.check_query_op(op)?;
                }
                self.pop_scope()?;
            }
            Statement::Break
            | Statement::Continue
            | Statement::ExternLib { .. }
            | Statement::ExternFunction { .. }
            | Statement::Load { .. }
            | Statement::LoadLocal { .. }
            | Statement::Enum { .. }
            | Statement::Module { .. } => {}
        }

        Ok(())
    }

    fn check_query_op(&mut self, op: &QueryOp) -> Result<()> {
        match op {
            QueryOp::Insert { assigns } => {
                for (_, expr) in assigns {
                    self.check_expression(expr)?;
                }
            }
            QueryOp::Update { condition, assigns } => {
                self.check_expression(condition)?;
                for (_, expr) in assigns {
                    self.check_expression(expr)?;
                }
            }
            QueryOp::Delete { condition } => {
                self.check_expression(condition)?;
            }
            QueryOp::Get(get) => {
                self.check_expression(&get.condition)?;
                self.push_scope();
                self.insert_binding(get.target.clone(), BindingState::default());
                self.check_statements(&get.body)?;
                self.pop_scope()?;
            }
            QueryOp::Export { .. } | QueryOp::Import { .. } => {}
        }
        Ok(())
    }

    fn ensure_binding_available(&self, name: &str) -> Result<()> {
        if let Some(state) = self.lookup_binding(name)
            && state.is_moved
        {
            return Err(self.ownership_error(MssError::UseAfterMove));
        }
        Ok(())
    }

    fn ensure_can_write(&self, name: &str) -> Result<()> {
        if self.unsafe_depth > 0 {
            return Ok(());
        }
        let state = self
            .lookup_binding(name)
            .ok_or_else(|| self.ownership_error(MssError::UseAfterMove))?;
        if state.mutable_borrow || state.immutable_borrows > 0 {
            return Err(self.ownership_error(MssError::MutationWhileShared));
        }
        Ok(())
    }

    fn ensure_can_move(&self, name: &str) -> Result<()> {
        let state = self
            .lookup_binding(name)
            .ok_or_else(|| self.ownership_error(MssError::UseAfterMove))?;
        if state.is_moved {
            return Err(self.ownership_error(MssError::UseAfterMove));
        }
        if self.unsafe_depth == 0 && (state.mutable_borrow || state.immutable_borrows > 0) {
            return Err(self.ownership_error(MssError::MoveWhileBorrowed));
        }
        Ok(())
    }

    /// Does a binding hold a `box[T]`?
    ///
    /// The declared type decides when there is one (`let b :box[i64]`); with
    /// no declaration the value's own type does, which is how `own::(x) :T`
    /// produces a box.
    fn binding_holds_box(declared: &DataType, value: Option<&Expression>) -> bool {
        if matches!(declared, DataType::Box { .. }) {
            return true;
        }
        value.is_some_and(|value| matches!(value.data_type(), DataType::Box { .. }))
    }

    fn ensure_can_drop(&self, name: &str) -> Result<()> {
        let state = self
            .lookup_binding(name)
            .ok_or_else(|| self.ownership_error(MssError::UseAfterMove))?;
        if state.is_moved {
            return Err(self.ownership_error(MssError::UseAfterMove));
        }
        if self.unsafe_depth == 0 && (state.mutable_borrow || state.immutable_borrows > 0) {
            return Err(self.ownership_error(MssError::DropWhileBorrowed));
        }
        Ok(())
    }

    fn ensure_borrow_allowed(&self, name: &str, is_mutable: bool) -> Result<()> {
        if self.unsafe_depth > 0 {
            return Ok(());
        }
        let state = self
            .lookup_binding(name)
            .ok_or_else(|| self.ownership_error(MssError::UseAfterMove))?;
        if state.is_moved {
            return Err(self.ownership_error(MssError::UseAfterMove));
        }
        if is_mutable {
            if state.mutable_borrow {
                return Err(self.ownership_error(MssError::MultipleMutableRefs));
            }
            if state.immutable_borrows > 0 {
                return Err(self.ownership_error(MssError::MutationWhileShared));
            }
        } else if state.mutable_borrow {
            return Err(self.ownership_error(MssError::MutationWhileShared));
        }
        Ok(())
    }

    fn register_borrow(&mut self, name: &str, is_mutable: bool) -> Result<()> {
        self.ensure_borrow_allowed(name, is_mutable)?;
        let state = match self.lookup_binding_mut(name) {
            Some(state) => state,
            None => return Err(self.ownership_error(MssError::UseAfterMove)),
        };
        if is_mutable {
            state.mutable_borrow = true;
        } else {
            state.immutable_borrows += 1;
        }
        Ok(())
    }

    fn release_borrow(&mut self, name: &str, is_mutable: bool) {
        if let Some(state) = self.lookup_binding_mut(name) {
            if is_mutable {
                state.mutable_borrow = false;
            } else if state.immutable_borrows > 0 {
                state.immutable_borrows -= 1;
            }
        }
    }

    fn ensure_return_is_safe(&self, expression: &Expression) -> Result<()> {
        let Some(function_context) = self.function_stack.last() else {
            return Ok(());
        };

        if let Some((target, is_mutable)) = Self::reference_target(Some(expression)) {
            let binding = self
                .semantic_binding(&target)
                .ok_or_else(|| self.ownership_error(MssError::BorrowOutOfScope))?;

            let is_reference_binding = matches!(
                binding.kind,
                BindingKind::SharedRef | BindingKind::MutableRef
            );
            let same_function_scope = binding.scope_id >= function_context.scope_id;

            if same_function_scope && !is_reference_binding {
                return Err(self.ownership_error(if is_mutable {
                    MssError::UnsafeViolation
                } else {
                    MssError::BorrowOutOfScope
                }));
            }
        }

        Ok(())
    }

    fn check_call_argument(&mut self, callee: &str, index: usize, arg: &Expression) -> Result<()> {
        let Some(expected) = self.callee_param_type(callee, index) else {
            return Ok(());
        };

        match expected {
            DataType::Ref { .. } => {
                if let Some((target, is_mutable)) = Self::reference_target(Some(arg)) {
                    if is_mutable {
                        return Err(self.ownership_error(MssError::MultipleMutableRefs));
                    }
                    self.ensure_borrow_allowed(&target, false)?;
                } else if let Some(name) = Self::identifier_name(arg)
                    && let Some(binding) = self.semantic_binding(&name)
                    && !matches!(
                        binding.kind,
                        BindingKind::SharedRef | BindingKind::MutableRef
                    )
                {
                    self.ensure_borrow_allowed(&name, false)?;
                }
            }
            DataType::RefMut { .. } => {
                if let Some((target, is_mutable)) = Self::reference_target(Some(arg)) {
                    if !is_mutable {
                        return Err(MireError::type_error_at(
                            self.current_span.line,
                            self.current_span.column,
                            format!(
                                "Function '{}' argument {} requires a mutable reference",
                                callee,
                                index + 1
                            ),
                        ));
                    }
                    self.ensure_borrow_allowed(&target, true)?;
                } else if let Some(name) = Self::identifier_name(arg)
                    && let Some(binding) = self.semantic_binding(&name)
                    && !matches!(binding.kind, BindingKind::MutableRef)
                {
                    self.ensure_borrow_allowed(&name, true)?;
                }
            }
            _ => {
                if let Some(source) = Self::identifier_name(arg)
                    // A name that is not a binding is not moved: it may be a
                    // function used as a value, and a function has no owner to
                    // give away.
                    && self.lookup_binding(&source).is_some()
                    && !Self::is_copy_data_type(&expected)
                {
                    self.ensure_can_move(&source)?;
                    if let Some(state) = self.lookup_binding_mut(&source) {
                        state.is_moved = true;
                    }
                }
            }
        }

        Ok(())
    }

    fn is_non_copy_binding(&self, name: &str) -> bool {
        self.semantic_binding(name)
            .map(|binding| !Self::is_copy_data_type(&binding.data_type))
            .unwrap_or(false)
    }

    /// Mark the binding a value reads as moved into its new owner.
    ///
    /// A value with a single owner -- a vector, a map, a box -- is moved when
    /// it is bound to another name: two names for one value would be two
    /// owners, and the value would be released twice. A string counts its
    /// holders, so it stays usable in both names.
    ///
    /// The move needs an owner on the other side: `set raw = (v :ptr)` only
    /// reads the vector, and the binding keeps it.
    fn mark_moved_source(&mut self, value: &Expression, target_ty: &DataType) -> Result<()> {
        if !crate::compiler::mir::has_single_owner(target_ty) {
            return Ok(());
        }
        let Some(name) = Self::identifier_name(value) else {
            return Ok(());
        };
        let Some(binding) = self.semantic_binding(&name) else {
            return Ok(());
        };
        if !crate::compiler::mir::has_single_owner(&binding.data_type) {
            return Ok(());
        }
        self.ensure_can_move(&name)?;
        if let Some(state) = self.lookup_binding_mut(&name) {
            state.is_moved = true;
        }
        Ok(())
    }

    fn mark_moved_if_non_copy(&mut self, name: &str) {
        if self.is_non_copy_binding(name)
            && let Some(state) = self.lookup_binding_mut(name)
        {
            state.is_moved = true;
        }
    }

    fn is_copy_data_type(data_type: &DataType) -> bool {
        matches!(
            data_type,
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
                | DataType::None
                | DataType::Str
                | DataType::Pointer(..)
                // An unresolved parameter type is not evidence of ownership.
                //
                // Every runtime and FFI signature is written `(ptr :ptr)`, and
                // `ptr` is not a recognised type name, so the borrow checker
                // saw `Unknown` for those parameters and treated them as
                // owning. That made each raw pointer single-use: asking whether
                // a Result was ok and then unwrapping it -- the pattern the
                // Result tests themselves use -- was rejected as a use after
                // move, on the second call, with nothing in the message about
                // pointers.
                //
                // Claiming a move out of a type the compiler does not know is
                // the wrong way to be wrong here. Ownership is enforced
                // statically and there are no destructors to double-run, so
                // guessing "owned" only rejects correct programs.
                | DataType::Unknown
                | DataType::Ref { .. }
                | DataType::RefMut { .. }
                | DataType::Array { .. }
                // An atomic cell is a handle to a cell that lives on the heap,
                // and the cell counts its holders: the program may hold the
                // same cell in more than one place, and the cell frees itself
                // when the last holder lets go of it. A cell that could only
                // be used once could not be shared with a thread at all,
                // which is the one thing it exists for.
                | DataType::Atomic { .. }
                // A tuple is a value aggregate. Its representation is copied
                // into the slot that holds it, so passing it does not move the
                // binding it came from.
                | DataType::Tuple { .. }
        )
    }

    fn ownership_error(&self, kind: MssError) -> MireError {
        MireError::ownership_error(self.current_span.line, self.current_span.column, kind)
    }

    fn statement_location(statement: &Statement) -> crate::error::Span {
        location::statement_location(statement)
    }

    fn semantic_binding(&self, name: &str) -> Option<&BindingInfo> {
        let indexes = self.semantic_model.bindings_by_name.get(name)?;
        let binding_depth = self.binding_scope_depth(name)?;
        indexes
            .iter()
            .rev()
            .filter_map(|index| self.semantic_model.bindings.get(*index))
            .find(|binding| binding.scope_depth == binding_depth)
    }

    fn reference_target(expression: Option<&Expression>) -> Option<(String, bool)> {
        match expression? {
            Expression::Reference {
                expr, is_mutable, ..
            } => Self::identifier_name(expr).map(|name| (name, *is_mutable)),
            _ => None,
        }
    }

    fn identifier_name(expression: &Expression) -> Option<String> {
        match expression {
            Expression::Identifier(ident) => Some(ident.name.clone()),
            _ => None,
        }
    }

    /// The type of the parameter at `index` of the callee.
    ///
    /// A function of Mire and a function of C answer the question the same
    /// way: the parameter decides whether the call takes the value over.
    ///
    /// The externs were left out of it, and that was a hole: `rt_vecs_push_ptr`
    /// takes a vector by value and hands the same storage back, and a program
    /// that used the vector after the call had two owners of one allocation.
    /// The runtime freed it twice, and said so with `double free detected in
    /// tcache 2`.
    fn callee_param_type(&self, callee: &str, index: usize) -> Option<DataType> {
        if let Some(function) = self.resolve_semantic_function(callee) {
            return function.params.get(index).cloned();
        }
        self.resolve_semantic_extern(callee)?
            .get(index)
            .cloned()
    }

    /// The parameters of the function of C a call reaches.
    fn resolve_semantic_extern(&self, callee: &str) -> Option<&Vec<DataType>> {
        self.semantic_model.extern_functions.get(callee)
    }

    fn resolve_semantic_function(&self, callee: &str) -> Option<&FunctionInfo> {
        if let Some(function) = self.semantic_model.functions.get(callee) {
            return Some(function);
        }

        let (receiver_name, method_name) = callee.split_once('.')?;
        let binding = self.semantic_binding(receiver_name)?;
        let struct_name = binding.data_type.struct_name()?;
        self.semantic_model
            .functions
            .get(&format!("{struct_name}.{method_name}"))
    }

    fn binding_scope_depth(&self, name: &str) -> Option<usize> {
        let depth = self.scopes.len().checked_sub(1)?;
        self.scopes
            .iter()
            .rev()
            .enumerate()
            .find_map(|(rev_index, scope)| scope.contains_key(name).then_some(depth - rev_index))
    }
}

#[cfg(test)]
mod tests {
    use super::{check_program, check_program_partial_with_origins};
    use crate::compiler::AnalysisSelection;
    use crate::compiler::semantic;
    use crate::parser::ast::{
        AssignmentTarget, DataType, Expression, Identifier, Literal, Program, Statement, Visibility,
    };
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn let_stmt(name: &str, value: Option<Expression>) -> Statement {
        Statement::Let {
            name: name.to_string(),
            data_type: DataType::Unknown,
            value,
            is_constant: false,
            is_mutable: false,
            is_static: false,
            visibility: Visibility::Public,
            name_line: 1,
            name_column: 1,
        }
    }

    fn ident(name: &str) -> Expression {
        Expression::Identifier(Identifier {
            name: name.to_string(),
            data_type: DataType::Unknown,
            line: 0,
            column: 0,
        })
    }

    fn ident_at(name: &str, line: usize, column: usize) -> Expression {
        Expression::Identifier(Identifier {
            name: name.to_string(),
            data_type: DataType::Unknown,
            line,
            column,
        })
    }

    #[test]
    fn rejects_assignment_while_shared_borrow_exists() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                let_stmt(
                    "r",
                    Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }),
                ),
                Statement::Assignment {
                    target: AssignmentTarget::Variable("x".to_string()),
                    value: Expression::Literal {
                        lit: Literal::Int(2),
                        line: 0,
                        column: 0,
                    },
                    is_mutable: true,
                    line: 0,
                    column: 0,
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Cannot mutate"));
    }

    #[test]
    fn rejects_mutable_borrow_while_shared_borrow_exists() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                let_stmt(
                    "r",
                    Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }),
                ),
                let_stmt(
                    "m",
                    Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: true,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }),
                ),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Cannot mutate"));
    }

    #[test]
    fn rejects_use_after_move() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                Statement::Move {
                    target: "y".to_string(),
                    value: ident_at("x", 10, 4),
                },
                Statement::Expression(ident_at("x", 12, 8)),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Use after move"));
        assert_eq!(err.line(), 12);
        assert_eq!(err.column(), 8);
    }

    #[test]
    fn releases_borrow_on_scope_exit() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                Statement::If {
                    condition: Expression::Literal {
                        lit: Literal::Bool(true),
                        line: 0,
                        column: 0,
                    },
                    then_branch: vec![let_stmt(
                        "r",
                        Some(Expression::Reference {
                            expr: Box::new(ident("x")),
                            is_mutable: false,
                            data_type: DataType::Unknown,
                            referenced_type: DataType::Unknown,
                        }),
                    )],
                    else_branch: None,
                },
                Statement::Assignment {
                    target: AssignmentTarget::Variable("x".to_string()),
                    value: Expression::Literal {
                        lit: Literal::Int(2),
                        line: 0,
                        column: 0,
                    },
                    is_mutable: true,
                    line: 0,
                    column: 0,
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program(&program, &semantic_model)
            .expect("borrow should be released when scope ends");
    }

    #[test]
    fn unsafe_allows_write_while_borrowed() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                let_stmt(
                    "r",
                    Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }),
                ),
                Statement::Unsafe {
                    line: 1,
                    column: 1,
                    body: vec![Statement::Assignment {
                        target: AssignmentTarget::Variable("x".to_string()),
                        value: Expression::Literal {
                            lit: Literal::Int(2),
                            line: 0,
                            column: 0,
                        },
                        is_mutable: true,
                        line: 0,
                        column: 0,
                    }],
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program(&program, &semantic_model)
            .expect("unsafe block should bypass borrow conflict checks");
    }

    #[test]
    fn rejects_returning_reference_to_local_binding() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![Statement::Function {
                name: "bad".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                params: vec![],
                body: vec![
                    let_stmt(
                        "x",
                        Some(Expression::Literal {
                            lit: Literal::Int(1),
                            line: 0,
                            column: 0,
                        }),
                    ),
                    Statement::Return(Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    })),
                ],
                return_type: DataType::shared_ref(DataType::Unknown),
                visibility: Visibility::Public,
                is_method: false,
                is_override: false,
                attributes: Vec::new(),
                name_line: 0,
                name_column: 0,
            }],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Borrow outlives owner scope"));
    }

    #[test]
    fn rejects_returning_reference_to_local_from_impl_method() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Type {
                    visibility: Visibility::Public,
                    name: "Point".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    parent: None,
                    fields: vec![],
                    attributes: vec![],
                    line: 0,
                    column: 0,
                    end_line: 0,
                    end_column: 0,
                },
                Statement::Impl {
                    trait_name: None,
                    type_name: "Point".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    methods: vec![Statement::Function {
                        name: "leak".to_string(),
                        type_params: Vec::new(),
                        type_param_bounds: Vec::new(),
                        params: vec![(
                            "self".to_string(),
                            DataType::StructNamed("Point".to_string()),
                        )],
                        body: vec![
                            let_stmt(
                                "tmp",
                                Some(Expression::Literal {
                                    lit: Literal::Int(1),
                                    line: 0,
                                    column: 0,
                                }),
                            ),
                            Statement::Return(Some(Expression::Reference {
                                expr: Box::new(ident("tmp")),
                                is_mutable: false,
                                data_type: DataType::Unknown,
                                referenced_type: DataType::Unknown,
                            })),
                        ],
                        return_type: DataType::shared_ref(DataType::Unknown),
                        visibility: Visibility::Public,
                        is_method: true,
                        is_override: false,
                        attributes: Vec::new(),
                        name_line: 0,
                        name_column: 0,
                    }],
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Borrow outlives owner scope"));
    }

    #[test]
    fn rejects_call_that_requires_mut_ref_but_receives_shared_ref() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Function {
                    name: "mutate".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![(
                        "value".to_string(),
                        DataType::mutable_ref(DataType::Unknown),
                    )],
                    body: vec![],
                    return_type: DataType::None,
                    visibility: Visibility::Public,
                    is_method: false,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                Statement::Expression(Expression::Call {
                    name: "mutate".to_string(),
                    name_line: 0,
                    name_column: 0,
                    args: vec![Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }],
                    type_args: Vec::new(),
                    data_type: DataType::Unknown,
                }),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("mutable reference"));
    }

    #[test]
    fn explicit_move_call_consumes_binding() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Let {
                    name: "item".to_string(),
                    data_type: DataType::StructNamed("Item".to_string()),
                    value: Some(Expression::Literal {
                        lit: Literal::None,
                        line: 0,
                        column: 0,
                    }),
                    is_constant: false,
                    is_mutable: false,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 1,
                    name_column: 1,
                },
                Statement::Expression(Expression::Call {
                    name: "move::".to_string(),
                    args: vec![ident("item")],
                    type_args: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                    data_type: DataType::Unknown,
                }),
                Statement::Expression(ident("item")),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Use after move"));
    }

    #[test]
    fn passing_copy_type_by_value_does_not_consume_binding() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Function {
                    name: "show".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![("value".to_string(), DataType::I64)],
                    body: vec![],
                    return_type: DataType::None,
                    visibility: Visibility::Public,
                    is_method: false,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                Statement::Expression(Expression::Call {
                    name: "show".to_string(),
                    args: vec![ident("x")],
                    type_args: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                    data_type: DataType::Unknown,
                }),
                Statement::Expression(ident("x")),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program(&program, &semantic_model).expect("copy-like values should remain usable");
    }

    /// A call whose parameter is a raw pointer does not take the value over.
    ///
    /// The parameter decides, and not the argument: `map::keys` takes a
    /// `ptr` and reads the storage through it, so the program keeps the
    /// ownership of the map. The lowering has to read the parameter the same
    /// way, or it empties the slot of the map and the map comes back empty.
    ///
    /// This test says that the borrow checker accepts the program. The
    /// behaviour at runtime is proved by
    /// `tests/Collections/Map/ownership.mire`, which reads the map through a
    /// raw pointer and then reads its entries again.
    #[test]
    fn passing_through_a_raw_pointer_does_not_consume_the_binding() {
        let map_type = DataType::Map {
            key_type: Box::new(DataType::Str),
            value_type: Box::new(DataType::I64),
        };
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Function {
                    name: "count".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![(
                        "values".to_string(),
                        DataType::Pointer(Box::new(DataType::Unknown)),
                    )],
                    body: vec![],
                    return_type: DataType::None,
                    visibility: Visibility::Public,
                    is_method: false,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
                Statement::Let {
                    name: "values".to_string(),
                    data_type: map_type,
                    value: Some(Expression::Literal {
                        lit: Literal::None,
                        line: 0,
                        column: 0,
                    }),
                    is_constant: false,
                    is_mutable: true,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 1,
                    name_column: 1,
                },
                Statement::Expression(Expression::Call {
                    name: "count".to_string(),
                    args: vec![ident("values")],
                    type_args: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                    data_type: DataType::Unknown,
                }),
                Statement::Expression(ident("values")),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program(&program, &semantic_model)
            .expect("a raw pointer does not take the map over");
    }

    /// A vector has one owner, so binding it to another name moves it.
    fn vector_program() -> Program {
        let vector = DataType::Vector {
            element_type: Box::new(DataType::I64),
            dynamic: true,
        };
        Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Let {
                    name: "values".to_string(),
                    data_type: vector.clone(),
                    value: Some(Expression::Literal {
                        lit: Literal::None,
                        line: 0,
                        column: 0,
                    }),
                    is_constant: false,
                    is_mutable: true,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 1,
                    name_column: 1,
                },
                Statement::Let {
                    name: "other".to_string(),
                    data_type: vector,
                    value: Some(ident("values")),
                    is_constant: false,
                    is_mutable: true,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 2,
                    name_column: 1,
                },
                Statement::Expression(ident("values")),
            ],
        }
    }

    #[test]
    fn binding_a_vector_to_another_name_moves_it() {
        // Two names for one vector would be two owners, and the vector would
        // be released twice. The second name takes it over.
        let program = vector_program();
        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{}", err).contains("Use after move"));
    }

    #[test]
    fn a_pointer_to_a_vector_does_not_move_it() {
        // The pointer only reads the vector: the binding keeps the ownership.
        let vector = DataType::Vector {
            element_type: Box::new(DataType::I64),
            dynamic: true,
        };
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Let {
                    name: "values".to_string(),
                    data_type: vector.clone(),
                    value: Some(Expression::Literal {
                        lit: Literal::None,
                        line: 0,
                        column: 0,
                    }),
                    is_constant: false,
                    is_mutable: true,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 1,
                    name_column: 1,
                },
                Statement::Let {
                    name: "raw".to_string(),
                    data_type: DataType::Pointer(Box::new(DataType::I64)),
                    value: Some(ident("values")),
                    is_constant: false,
                    is_mutable: true,
                    is_static: false,
                    visibility: Visibility::Public,
                    name_line: 2,
                    name_column: 1,
                },
                Statement::Expression(ident("values")),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program(&program, &semantic_model).expect("a pointer does not take the vector over");
    }

    #[test]
    fn partial_borrowck_skips_unselected_top_level_statements() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                let_stmt(
                    "r",
                    Some(Expression::Reference {
                        expr: Box::new(ident("x")),
                        is_mutable: false,
                        data_type: DataType::Unknown,
                        referenced_type: DataType::Unknown,
                    }),
                ),
                Statement::Assignment {
                    target: AssignmentTarget::Variable("x".to_string()),
                    value: Expression::Literal {
                        lit: Literal::Int(2),
                        line: 0,
                        column: 0,
                    },
                    is_mutable: true,
                    line: 0,
                    column: 0,
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program_partial_with_origins(
            &program,
            &semantic_model,
            &[
                PathBuf::from("test.mire"),
                PathBuf::from("test.mire"),
                PathBuf::from("test.mire"),
            ],
            &HashMap::new(),
            &AnalysisSelection {
                statement_mask: vec![true, true, false],
                ..AnalysisSelection::default()
            },
        )
        .expect("masked borrow check should skip unselected top-level statements");
    }

    #[test]
    fn partial_borrowck_can_skip_unchanged_impl_methods() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }),
                ),
                Statement::Impl {
                    trait_name: None,
                    type_name: "Point".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    methods: vec![
                        Statement::Function {
                            name: "good".to_string(),
                            type_params: Vec::new(),
                            type_param_bounds: Vec::new(),
                            params: vec![],
                            body: vec![Statement::Expression(Expression::Literal {
                                lit: Literal::Int(1),
                                line: 0,
                                column: 0,
                            })],
                            return_type: DataType::None,
                            visibility: Visibility::Public,
                            is_method: true,
                            is_override: false,
                            attributes: Vec::new(),
                            name_line: 0,
                            name_column: 0,
                        },
                        Statement::Function {
                            name: "bad".to_string(),
                            type_params: Vec::new(),
                            type_param_bounds: Vec::new(),
                            params: vec![],
                            body: vec![
                                let_stmt(
                                    "r",
                                    Some(Expression::Reference {
                                        expr: Box::new(ident("x")),
                                        is_mutable: false,
                                        data_type: DataType::Unknown,
                                        referenced_type: DataType::Unknown,
                                    }),
                                ),
                                Statement::Assignment {
                                    target: AssignmentTarget::Variable("x".to_string()),
                                    value: Expression::Literal {
                                        lit: Literal::Int(2),
                                        line: 0,
                                        column: 0,
                                    },
                                    is_mutable: true,
                                    line: 0,
                                    column: 0,
                                },
                            ],
                            return_type: DataType::None,
                            visibility: Visibility::Public,
                            is_method: true,
                            is_override: false,
                            attributes: Vec::new(),
                            name_line: 0,
                            name_column: 0,
                        },
                    ],
                },
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        check_program_partial_with_origins(
            &program,
            &semantic_model,
            &[PathBuf::from("test.mire"), PathBuf::from("test.mire")],
            &HashMap::new(),
            &AnalysisSelection {
                statement_mask: vec![true, true],
                nested_statement_masks: HashMap::from([(
                    "impl::Point".to_string(),
                    vec![true, false],
                )]),
            },
        )
        .expect("partial borrow check should skip unchanged impl method");
    }

    #[test]
    fn later_global_binding_does_not_hide_local_ref_escape() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![
                Statement::Function {
                    name: "leak".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![],
                    body: vec![
                        let_stmt(
                            "x",
                            Some(Expression::Literal {
                                lit: Literal::Int(1),
                                line: 0,
                                column: 0,
                            }),
                        ),
                        Statement::Return(Some(Expression::Reference {
                            expr: Box::new(ident("x")),
                            is_mutable: false,
                            data_type: DataType::Unknown,
                            referenced_type: DataType::Unknown,
                        })),
                    ],
                    return_type: DataType::shared_ref(DataType::Unknown),
                    visibility: Visibility::Public,
                    is_method: false,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
                let_stmt(
                    "x",
                    Some(Expression::Literal {
                        lit: Literal::Int(2),
                        line: 0,
                        column: 0,
                    }),
                ),
            ],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(format!("{err}").contains("Borrow"), "{err}");
    }

    #[test]
    fn a_trait_method_returning_local_ref_is_rejected() {
        // The same refusal in a trait implementation: the trait does not make
        // the local of the method live longer than the method does. The test
        // before this one says the same about an implementation of its own,
        // and it names the exact diagnostic.
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![Statement::Impl {
                trait_name: Some("Leaky".to_string()),
                type_name: "Point".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                methods: vec![Statement::Function {
                    name: "leak".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![(
                        "self".to_string(),
                        DataType::StructNamed("Point".to_string()),
                    )],
                    body: vec![
                        let_stmt(
                            "x",
                            Some(Expression::Literal {
                                lit: Literal::Int(1),
                                line: 0,
                                column: 0,
                            }),
                        ),
                        Statement::Return(Some(Expression::Reference {
                            expr: Box::new(ident("x")),
                            is_mutable: false,
                            data_type: DataType::Unknown,
                            referenced_type: DataType::Unknown,
                        })),
                    ],
                    return_type: DataType::shared_ref(DataType::Unknown),
                    visibility: Visibility::Public,
                    is_method: true,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                }],
            }],
        };

        let semantic_model = semantic::analyze_program(&program);
        let err = check_program(&program, &semantic_model).unwrap_err();
        assert!(
            format!("{err}").contains("Borrow outlives owner scope"),
            "{err}"
        );
    }
}
