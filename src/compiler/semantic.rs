use std::collections::HashMap;

use crate::canonical_fn_name;
use crate::parser::ast::{AssignmentTarget, DataType, Expression, Program, QueryOp, Statement};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionInfo {
    pub params: Vec<DataType>,
    pub return_type: DataType,
    pub is_method: bool,
    pub scope_id: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingKind {
    Value,
    SharedRef,
    MutableRef,
    Boxed,
    Parameter,
    QueryBinding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingInfo {
    pub name: String,
    pub data_type: DataType,
    pub scope_id: usize,
    pub scope_depth: usize,
    pub kind: BindingKind,
    pub reference_target: Option<String>,
    pub declared_in_unsafe: bool,
    pub is_constant: bool,
    pub is_static: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeInfo {
    pub id: usize,
    pub parent_id: Option<usize>,
    pub depth: usize,
    pub is_unsafe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BorrowKind {
    Shared,
    Mutable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowFact {
    pub owner: String,
    pub borrower: String,
    pub kind: BorrowKind,
    pub scope_id: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveFact {
    pub target: String,
    pub source: Option<String>,
    pub scope_id: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SemanticModel {
    pub functions: HashMap<String, FunctionInfo>,
    /// The parameters of every extern the program declares.
    ///
    /// The borrow checker reads them the way it reads the parameters of a
    /// function of Mire: a parameter of a type with a single owner -- a
    /// vector, a map, a box -- takes the value over, and the caller must not
    /// use it again. A function of C is not an exception: `rt_vecs_push_ptr`
    /// takes the vector by value and hands the same storage back, and a
    /// program that used the vector after the call had two owners of one
    /// allocation.
    pub extern_functions: HashMap<String, Vec<DataType>>,
    pub bindings: Vec<BindingInfo>,
    pub bindings_by_name: HashMap<String, Vec<usize>>,
    pub scopes: Vec<ScopeInfo>,
    pub borrow_facts: Vec<BorrowFact>,
    pub move_facts: Vec<MoveFact>,
    pub drop_facts: Vec<(String, usize)>,
    pub unsafe_blocks: usize,
    pub move_statements: usize,
    pub drop_statements: usize,
}

pub fn analyze_program(program: &Program) -> SemanticModel {
    let mut builder = SemanticModelBuilder::new();
    builder.visit_statements(&program.statements);
    builder.model
}

struct SemanticModelBuilder {
    model: SemanticModel,
    scope_depth: usize,
    scope_stack: Vec<usize>,
    unsafe_depth: usize,
    next_scope_id: usize,
    impl_owner_stack: Vec<String>,
}

impl SemanticModelBuilder {
    fn new() -> Self {
        Self {
            model: SemanticModel {
                scopes: vec![ScopeInfo {
                    id: 0,
                    parent_id: None,
                    depth: 0,
                    is_unsafe: false,
                }],
                ..SemanticModel::default()
            },
            scope_depth: 0,
            scope_stack: vec![0],
            unsafe_depth: 0,
            next_scope_id: 1,
            impl_owner_stack: Vec::new(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::analyze_program;
    use crate::parser::ast::{
        DataType, Expression, Identifier, Literal, Program, Statement, Visibility,
    };

    fn ident(name: &str) -> Expression {
        Expression::Identifier(Identifier {
            name: name.to_string(),
            data_type: DataType::Unknown,
            line: 0,
            column: 0,
        })
    }

    #[test]
    fn registers_impl_methods_with_qualified_names() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![Statement::Impl {
                trait_name: None,
                type_name: "Point".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                methods: vec![Statement::Function {
                    name: "draw".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![(
                        "self".to_string(),
                        DataType::StructNamed("Point".to_string()),
                    )],
                    body: vec![],
                    return_type: DataType::None,
                    visibility: Visibility::Public,
                    is_method: true,
                    is_override: false,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                }],
            }],
        };

        let model = analyze_program(&program);
        assert!(model.functions.contains_key("Point.draw"));
    }

    #[test]
    fn tracks_unsafe_scope_and_drop_move_facts() {
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![Statement::Unsafe {
                line: 1,
                column: 1,
                body: vec![
                    Statement::Let {
                        name: "x".to_string(),
                        data_type: DataType::I64,
                        value: Some(Expression::Literal {
                            lit: Literal::Int(1),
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
                    Statement::Move {
                        target: "y".to_string(),
                        value: ident("x"),
                    },
                    Statement::Drop { value: ident("y") },
                ],
            }],
        };

        let model = analyze_program(&program);
        assert_eq!(model.unsafe_blocks, 1);
        assert_eq!(model.move_statements, 1);
        assert_eq!(model.drop_statements, 1);
        assert!(
            model
                .bindings
                .iter()
                .any(|binding| binding.declared_in_unsafe)
        );
    }
}

impl SemanticModelBuilder {
    fn visit_statements(&mut self, statements: &[Statement]) {
        for statement in statements {
            self.visit_statement(statement);
        }
    }

    fn visit_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Let {
                name,
                data_type,
                value,
                is_constant,
                is_static,
                ..
            } => {
                self.register_binding(
                    name.clone(),
                    data_type.clone(),
                    Self::binding_kind(data_type, value.as_ref(), false),
                    Self::reference_target(value.as_ref()),
                    *is_constant,
                    *is_static,
                );
                if let Some(expr) = value {
                    self.visit_expression(expr);
                }
            }
            Statement::LetTuple { names, value, .. } => {
                self.visit_expression(value);
                let element_types = match value.data_type() {
                    DataType::Tuple { elements } => elements,
                    _ => Vec::new(),
                };
                for (index, name) in names.iter().enumerate() {
                    let data_type = element_types
                        .get(index)
                        .cloned()
                        .unwrap_or(DataType::Unknown);
                    self.register_binding(
                        name.clone(),
                        data_type,
                        BindingKind::Value,
                        None,
                        false,
                        false,
                    );
                }
            }
            Statement::Assignment { target, value, .. } => {
                if let Some((owner, kind)) = Self::reference_details(value) {
                    self.model.borrow_facts.push(BorrowFact {
                        owner,
                        borrower: target
                            .binding_name()
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| target.to_string()),
                        kind,
                        scope_id: self.current_scope_id(),
                    });
                }
                if let AssignmentTarget::Index { target, index } = target {
                    self.visit_expression(target);
                    self.visit_expression(index);
                }
                self.visit_expression(value)
            }
            Statement::Function {
                name,
                params,
                body,
                return_type,
                is_method,
                ..
            } => {
                let function_name = self.current_function_name(name);
                self.model.functions.insert(
                    function_name,
                    FunctionInfo {
                        params: params.iter().map(|(_, ty)| ty.clone()).collect(),
                        return_type: return_type.clone(),
                        is_method: *is_method,
                        scope_id: self.next_scope_id,
                    },
                );
                self.with_scope(|builder| {
                    for (param_name, param_type) in params {
                        builder.register_binding(
                            param_name.clone(),
                            param_type.clone(),
                            Self::binding_kind(param_type, None, true),
                            None,
                            false,
                            false,
                        );
                    }
                    builder.visit_statements(body);
                });
            }
            Statement::Return(expr) => {
                if let Some(expr) = expr {
                    self.visit_expression(expr);
                }
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.visit_expression(condition);
                self.with_scope(|builder| builder.visit_statements(then_branch));
                if let Some(else_branch) = else_branch {
                    self.with_scope(|builder| builder.visit_statements(else_branch));
                }
            }
            Statement::While { condition, body } => {
                self.visit_expression(condition);
                self.with_scope(|builder| builder.visit_statements(body));
            }
            Statement::For {
                variable,
                index,
                iterable,
                body,
                ..
            } => {
                self.visit_expression(iterable);
                self.with_scope(|builder| {
                    builder.register_binding(
                        variable.clone(),
                        DataType::Anything,
                        BindingKind::Value,
                        None,
                        false,
                        false,
                    );
                    if let Some(index_name) = index {
                        builder.register_binding(
                            index_name.clone(),
                            DataType::I64,
                            BindingKind::Value,
                            None,
                            false,
                            false,
                        );
                    }
                    builder.visit_statements(body)
                });
            }
            Statement::Find {
                variable,
                iterable,
                body,
                ..
            } => {
                self.visit_expression(iterable);
                self.with_scope(|builder| {
                    builder.register_binding(
                        variable.clone(),
                        DataType::Anything,
                        BindingKind::Value,
                        None,
                        false,
                        false,
                    );
                    builder.visit_statements(body)
                });
            }
            Statement::Expression(expr) => self.visit_expression(expr),
            Statement::Match {
                value,
                cases,
                default,
            } => {
                self.visit_expression(value);
                for (case_expr, body) in cases {
                    // Skip pattern - it's just a value for comparison
                    self.with_scope(|builder| {
                        builder.register_match_pattern_bindings(case_expr);
                        builder.visit_statements(body);
                    });
                }
                self.with_scope(|builder| builder.visit_statements(default));
            }
            Statement::Impl {
                type_name, methods, ..
            } => {
                self.impl_owner_stack.push(type_name.clone());
                self.visit_statements(methods);
                self.impl_owner_stack.pop();
            }
            Statement::Type { fields, .. } => {
                self.visit_statements(fields);
            }
            Statement::Skill { .. } => {}
            Statement::Unsafe { body, .. } => {
                self.model.unsafe_blocks += 1;
                self.unsafe_depth += 1;
                self.with_scope(|builder| builder.visit_statements(body));
                self.unsafe_depth = self.unsafe_depth.saturating_sub(1);
            }
            Statement::Asm { instructions } => {
                for (_, expr) in instructions {
                    self.visit_expression(expr);
                }
            }
            Statement::Query { bindings, ops, .. } => {
                self.with_scope(|builder| {
                    for binding in bindings {
                        builder.register_binding(
                            binding.target.clone(),
                            DataType::Anything,
                            BindingKind::QueryBinding,
                            None,
                            false,
                            false,
                        );
                        builder.register_binding(
                            binding.alias.clone(),
                            DataType::Anything,
                            BindingKind::QueryBinding,
                            None,
                            false,
                            false,
                        );
                    }
                    for op in ops {
                        builder.visit_query_op(op);
                    }
                });
            }
            Statement::Drop { value } => {
                self.visit_expression(value);
                if let Some(name) = Self::identifier_name(value) {
                    self.model.drop_facts.push((name, self.current_scope_id()));
                    self.model.drop_statements += 1;
                }
            }
            Statement::New { value, .. } | Statement::Own { value, .. } => {
                if let Some(value) = value {
                    self.visit_expression(value);
                }
            }
            Statement::Move { target, value } => {
                self.visit_expression(value);
                self.model.move_facts.push(MoveFact {
                    target: target.clone(),
                    source: Self::identifier_name(value),
                    scope_id: self.current_scope_id(),
                });
                self.model.move_statements += 1;
            }
            Statement::ExternFunction {
                name, params, ..
            } => {
                // The parameters of a function of C say the same thing the
                // parameters of a function of Mire say: a parameter of a type
                // with a single owner takes the value over.
                self.model.extern_functions.insert(
                    canonical_fn_name(name),
                    params.iter().map(|(_, ty)| ty.clone()).collect(),
                );
            }
            Statement::Break
            | Statement::Continue
            | Statement::ExternLib { .. }
            | Statement::Load { .. }
            | Statement::LoadLocal { .. }
            | Statement::Enum { .. }
            | Statement::Module { .. } => {}
        }
    }

    fn visit_expression(&mut self, expression: &Expression) {
        match expression {
            Expression::Ascription { expr, .. } => {
                self.visit_expression(expr);
            }
            Expression::BinaryOp { left, right, .. } => {
                self.visit_expression(left);
                self.visit_expression(right);
            }
            Expression::UnaryOp { operand, .. } => self.visit_expression(operand),
            Expression::NamedArg { value, .. } => self.visit_expression(value),
            Expression::Call { args, .. }
            | Expression::Tuple { elements: args, .. }
            | Expression::List { elements: args, .. } => {
                for arg in args {
                    self.visit_expression(arg);
                }
            }
            Expression::Dict { entries, .. } => {
                for (key, value) in entries {
                    self.visit_expression(key);
                    self.visit_expression(value);
                }
            }
            Expression::Index { target, index, .. } => {
                self.visit_expression(target);
                self.visit_expression(index);
            }
            Expression::MemberAccess { target, .. }
            | Expression::Dereference { expr: target, .. }
            | Expression::Box { value: target, .. } => {
                self.visit_expression(target);
            }
            Expression::Reference {
                expr: target,
                is_mutable,
                ..
            } => {
                if let Some(owner) = Self::identifier_name(target) {
                    self.model.borrow_facts.push(BorrowFact {
                        owner,
                        borrower: "<expr>".to_string(),
                        kind: if *is_mutable {
                            BorrowKind::Mutable
                        } else {
                            BorrowKind::Shared
                        },
                        scope_id: self.current_scope_id(),
                    });
                }
                self.visit_expression(target);
            }
            Expression::Closure { .. } => {
                if let Expression::Closure {
                    params,
                    capture,
                    body,
                    ..
                } = expression
                {
                    self.with_scope(|builder| {
                        for (name, data_type) in capture {
                            builder.register_binding(
                                name.clone(),
                                data_type.clone(),
                                BindingKind::Value,
                                None,
                                false,
                                false,
                            );
                        }
                        for (name, data_type) in params {
                            builder.register_binding(
                                name.clone(),
                                data_type.clone(),
                                Self::binding_kind(data_type, None, true),
                                None,
                                false,
                                false,
                            );
                        }
                        builder.visit_statements(body);
                    });
                }
            }
            Expression::Pipeline { input, stage, .. } => {
                self.visit_expression(input);
                self.visit_expression(stage);
            }
            Expression::Match {
                value,
                cases,
                default,
                ..
            } => {
                self.visit_expression(value);
                for (pattern, result) in cases {
                    // Skip pattern - it's just a value for comparison, not a real expression
                    self.with_scope(|builder| {
                        builder.register_match_pattern_bindings(pattern);
                        builder.visit_expression(result);
                    });
                }
                self.visit_expression(default);
            }
            Expression::EnumVariantPath { .. } => {}
            Expression::EnumVariant { payloads, .. } => {
                for payload in payloads {
                    self.visit_expression(payload);
                }
            }
            Expression::Try { expr, .. } => {
                self.visit_expression(expr);
            }
            Expression::Ok { value, .. }
            | Expression::Err { value, .. }
            | Expression::Some { value, .. } => {
                self.visit_expression(value);
            }
            Expression::Literal { .. } | Expression::Identifier(_) => {}
            Expression::UseMacro { inner, .. } => {
                self.visit_expression(inner);
            }
            Expression::MacroCall { inner, .. } => {
                self.visit_expression(inner);
            }
            Expression::Catch { body, .. } => {
                for statement in body {
                    self.visit_statement(statement);
                }
            }
        }
    }

    fn register_binding(
        &mut self,
        name: String,
        data_type: DataType,
        kind: BindingKind,
        reference_target: Option<String>,
        is_constant: bool,
        is_static: bool,
    ) {
        let index = self.model.bindings.len();
        self.model.bindings.push(BindingInfo {
            name: name.clone(),
            data_type,
            scope_id: self.current_scope_id(),
            scope_depth: self.scope_depth,
            kind,
            reference_target,
            declared_in_unsafe: self.unsafe_depth > 0,
            is_constant,
            is_static,
        });
        self.model
            .bindings_by_name
            .entry(name)
            .or_default()
            .push(index);
    }

    fn register_match_pattern_bindings(&mut self, pattern: &Expression) {
        if let Expression::EnumVariant { payloads, .. } = pattern {
            for payload in payloads {
                if let Expression::Identifier(ident) = payload {
                    self.register_binding(
                        ident.name.clone(),
                        DataType::Anything,
                        BindingKind::Value,
                        None,
                        false,
                        false,
                    );
                }
            }
        }
    }

    fn with_scope<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Self),
    {
        let parent_id = self.scope_stack.last().copied();
        let scope_id = self.next_scope_id;
        self.next_scope_id += 1;
        self.model.scopes.push(ScopeInfo {
            id: scope_id,
            parent_id,
            depth: self.scope_depth + 1,
            is_unsafe: self.unsafe_depth > 0,
        });
        self.scope_depth += 1;
        self.scope_stack.push(scope_id);
        f(self);
        self.scope_stack.pop();
        self.scope_depth = self.scope_depth.saturating_sub(1);
    }

    fn current_scope_id(&self) -> usize {
        self.scope_stack.last().copied().unwrap_or(0)
    }

    fn current_function_name(&self, name: &str) -> String {
        canonical_fn_name(
            &self
                .impl_owner_stack
                .last()
                .map(|owner| format!("{owner}.{name}"))
                .unwrap_or_else(|| name.to_string()),
        )
    }

    fn binding_kind(
        data_type: &DataType,
        value: Option<&Expression>,
        is_parameter: bool,
    ) -> BindingKind {
        if is_parameter {
            return match data_type {
                DataType::Ref { .. } => BindingKind::SharedRef,
                DataType::RefMut { .. } => BindingKind::MutableRef,
                DataType::Box { .. } => BindingKind::Boxed,
                _ => BindingKind::Parameter,
            };
        }
        match data_type {
            DataType::Ref { .. } => BindingKind::SharedRef,
            DataType::RefMut { .. } => BindingKind::MutableRef,
            DataType::Box { .. } => BindingKind::Boxed,
            _ => match value {
                Some(Expression::Reference { is_mutable, .. }) => {
                    if *is_mutable {
                        BindingKind::MutableRef
                    } else {
                        BindingKind::SharedRef
                    }
                }
                Some(Expression::Box { .. }) => BindingKind::Boxed,
                _ => BindingKind::Value,
            },
        }
    }

    fn reference_target(value: Option<&Expression>) -> Option<String> {
        match value? {
            Expression::Reference { expr, .. } => Self::identifier_name(expr),
            _ => None,
        }
    }

    fn reference_details(value: &Expression) -> Option<(String, BorrowKind)> {
        match value {
            Expression::Reference {
                expr, is_mutable, ..
            } => Self::identifier_name(expr).map(|owner| {
                (
                    owner,
                    if *is_mutable {
                        BorrowKind::Mutable
                    } else {
                        BorrowKind::Shared
                    },
                )
            }),
            _ => None,
        }
    }

    fn identifier_name(expression: &Expression) -> Option<String> {
        match expression {
            Expression::Identifier(ident) => Some(ident.name.clone()),
            _ => None,
        }
    }

    fn visit_query_op(&mut self, op: &QueryOp) {
        match op {
            QueryOp::Insert { assigns } => {
                for (_, expr) in assigns {
                    self.visit_expression(expr);
                }
            }
            QueryOp::Update { condition, assigns } => {
                self.visit_expression(condition);
                for (_, expr) in assigns {
                    self.visit_expression(expr);
                }
            }
            QueryOp::Delete { condition } => self.visit_expression(condition),
            QueryOp::Get(get) => {
                self.visit_expression(&get.condition);
                self.with_scope(|builder| {
                    builder.register_binding(
                        get.target.clone(),
                        DataType::Anything,
                        BindingKind::QueryBinding,
                        None,
                        false,
                        false,
                    );
                    builder.visit_statements(&get.body);
                });
            }
            QueryOp::Export { .. } | QueryOp::Import { .. } => {}
        }
    }
}
