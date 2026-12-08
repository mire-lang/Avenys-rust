use super::{
    check_program_types, check_program_types_partial_with_origins, check_program_types_with_origins,
};
use crate::compiler::AnalysisSelection;
use crate::parse;
use crate::parser::ast::{
    AssignmentTarget, DataType, Expression, Identifier, Literal, Program, Statement, Visibility,
};
use std::collections::HashMap;
use std::path::PathBuf;

#[test]
fn infers_unknown_let_from_literal() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![Statement::Let {
            name: "x".to_string(),
            data_type: DataType::Unknown,
            value: Some(Expression::Literal {
                lit: Literal::Int(42),
                line: 0,
                column: 0,
            }),
            is_constant: false,
            is_mutable: false,
            is_static: false,
            visibility: Visibility::Public,
            name_line: 1,
            name_column: 1,
        }],
    };

    check_program_types(&mut program, "").expect("type check must pass");

    match &program.statements[0] {
        Statement::Let { data_type, .. } => assert_eq!(*data_type, DataType::I64),
        _ => panic!("expected let"),
    }
}

#[test]
fn resolves_identifier_type() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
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
            Statement::Expression(Expression::Identifier(Identifier {
                name: "x".to_string(),
                data_type: DataType::Unknown,
                line: 0,
                column: 0,
            })),
        ],
    };

    check_program_types(&mut program, "").expect("type check must pass");

    match &program.statements[1] {
        Statement::Expression(Expression::Identifier(ident)) => {
            assert_eq!(ident.data_type, DataType::I64)
        }
        _ => panic!("expected expression identifier"),
    }
}

#[test]
fn infers_function_call_return_type() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Function {
                name: "sum".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                params: vec![
                    ("a".to_string(), DataType::I64),
                    ("b".to_string(), DataType::I64),
                ],
                body: vec![Statement::Return(Some(Expression::BinaryOp {
                    operator: "+".to_string(),
                    left: Box::new(Expression::Identifier(Identifier {
                        name: "a".to_string(),
                        data_type: DataType::Unknown,
                        line: 0,
                        column: 0,
                    })),
                    right: Box::new(Expression::Identifier(Identifier {
                        name: "b".to_string(),
                        data_type: DataType::Unknown,
                        line: 0,
                        column: 0,
                    })),
                    data_type: DataType::Unknown,
                }))],
                return_type: DataType::Unknown,
                visibility: Visibility::Public,
                is_method: false,
                attributes: Vec::new(),
                name_line: 0,
                name_column: 0,
            },
            Statement::Expression(Expression::Call {
                name: "sum".to_string(),
                name_line: 0,
                name_column: 0,
                args: vec![
                    Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    },
                    Expression::Literal {
                        lit: Literal::Int(2),
                        line: 0,
                        column: 0,
                    },
                ],
                type_args: Vec::new(),
                data_type: DataType::Unknown,
            }),
        ],
    };

    check_program_types(&mut program, "").expect("type check must pass");

    match &program.statements[1] {
        Statement::Expression(Expression::Call { data_type, .. }) => {
            assert_eq!(*data_type, DataType::I64)
        }
        _ => panic!("expected call expression"),
    }
}

#[test]
fn fails_on_undefined_identifier() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![Statement::Expression(Expression::Identifier(Identifier {
            name: "missing".to_string(),
            data_type: DataType::Unknown,
            line: 0,
            column: 0,
        }))],
    };

    let err = check_program_types(&mut program, "").expect_err("must fail");
    assert!(err.to_string().contains("Unknown identifier 'missing'"));
}

#[test]
fn fails_on_assignment_type_mismatch() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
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
            Statement::Assignment {
                target: AssignmentTarget::Variable("x".to_string()),
                value: Expression::Literal {
                    lit: Literal::Str("bad".to_string()),
                    line: 0,
                    column: 0,
                },
                is_mutable: true,
                line: 0,
                column: 0,
            },
        ],
    };

    let err = check_program_types(&mut program, "").expect_err("must fail");
    assert!(
        err.to_string()
            .contains("Type mismatch in assignment to 'x'")
    );
}

#[test]
fn accepts_builtin_calls() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Expression(Expression::Call {
                name: "dasu".to_string(),
                args: vec![Expression::Literal {
                    lit: Literal::Str("hello".to_string()),
                    line: 0,
                    column: 0,
                }],
                type_args: Vec::new(),
                name_line: 0,
                name_column: 0,
                data_type: DataType::Unknown,
            }),
            Statement::Expression(Expression::Call {
                name: "len".to_string(),
                name_line: 0,
                name_column: 0,
                args: vec![Expression::Literal {
                    lit: Literal::List(vec![
                        Expression::Literal {
                            lit: Literal::Int(1),
                            line: 0,
                            column: 0,
                        },
                        Expression::Literal {
                            lit: Literal::Int(2),
                            line: 0,
                            column: 0,
                        },
                    ]),
                    line: 0,
                    column: 0,
                }],
                type_args: Vec::new(),
                data_type: DataType::Unknown,
            }),
        ],
    };

    check_program_types(&mut program, "").expect("type check must pass");

    match &program.statements[0] {
        Statement::Expression(Expression::Call { data_type, .. }) => {
            assert_eq!(*data_type, DataType::None)
        }
        _ => panic!("expected call expression"),
    }
    match &program.statements[1] {
        Statement::Expression(Expression::Call { data_type, .. }) => {
            assert_eq!(*data_type, DataType::I64)
        }
        _ => panic!("expected call expression"),
    }
}

#[test]
fn allows_unknown_in_logical_binary_ops() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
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
            Statement::Let {
                name: "b".to_string(),
                data_type: DataType::Unknown,
                value: None,
                is_constant: false,
                is_mutable: false,
                is_static: false,
                visibility: Visibility::Public,
                name_line: 1,
                name_column: 1,
            },
            Statement::Expression(Expression::BinaryOp {
                operator: "&&".to_string(),
                left: Box::new(Expression::Identifier(Identifier {
                    name: "a".to_string(),
                    data_type: DataType::Unknown,
                    line: 0,
                    column: 0,
                })),
                right: Box::new(Expression::Identifier(Identifier {
                    name: "b".to_string(),
                    data_type: DataType::Unknown,
                    line: 0,
                    column: 0,
                })),
                data_type: DataType::Unknown,
            }),
        ],
    };

    check_program_types(&mut program, "").expect("type check must pass");
}

#[test]
fn partial_typecheck_rechecks_only_selected_top_level_statements() {
    let mut previous = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Let {
                name: "x".to_string(),
                data_type: DataType::Unknown,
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
            Statement::Let {
                name: "y".to_string(),
                data_type: DataType::Unknown,
                value: Some(Expression::Identifier(Identifier {
                    name: "x".to_string(),
                    data_type: DataType::Unknown,
                    line: 0,
                    column: 0,
                })),
                is_constant: false,
                is_mutable: false,
                is_static: false,
                visibility: Visibility::Public,
                name_line: 1,
                name_column: 1,
            },
        ],
    };
    check_program_types(&mut previous, "").expect("baseline type check must pass");

    let mut current = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Let {
                name: "x".to_string(),
                data_type: DataType::Unknown,
                value: Some(Expression::Literal {
                    lit: Literal::Int(2),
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
            previous.statements[1].clone(),
        ],
    };

    let origins = vec![PathBuf::from("test.mire"), PathBuf::from("test.mire")];
    check_program_types_partial_with_origins(
        &mut current,
        "",
        &origins,
        &HashMap::new(),
        &AnalysisSelection {
            statement_mask: vec![true, false],
            ..AnalysisSelection::default()
        },
    )
    .expect("partial type check must pass");

    match &current.statements[0] {
        Statement::Let { data_type, .. } => assert_eq!(*data_type, DataType::I64),
        _ => panic!("expected let"),
    }

    match &current.statements[1] {
        Statement::Let {
            data_type,
            value: Some(Expression::Identifier(ident)),
            ..
        } => {
            assert_eq!(*data_type, DataType::I64);
            assert_eq!(ident.data_type, DataType::I64);
        }
        _ => panic!("expected reused typed let"),
    }
}

#[test]
fn partial_typecheck_can_skip_unchanged_impl_methods() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![Statement::Impl {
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
                    body: vec![Statement::Return(Some(Expression::Literal {
                        lit: Literal::Int(1),
                        line: 0,
                        column: 0,
                    }))],
                    return_type: DataType::I64,
                    visibility: Visibility::Public,
                    is_method: true,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
                Statement::Function {
                    name: "bad".to_string(),
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![],
                    body: vec![Statement::Return(Some(Expression::Identifier(
                        Identifier {
                            name: "missing".to_string(),
                            data_type: DataType::Unknown,
                            line: 0,
                            column: 0,
                        },
                    )))],
                    return_type: DataType::I64,
                    visibility: Visibility::Public,
                    is_method: true,
                    attributes: Vec::new(),
                    name_line: 0,
                    name_column: 0,
                },
            ],
        }],
    };

    check_program_types_partial_with_origins(
        &mut program,
        "",
        &[PathBuf::from("test.mire")],
        &HashMap::new(),
        &AnalysisSelection {
            statement_mask: vec![true],
            nested_statement_masks: HashMap::from([("impl::Point".to_string(), vec![true, false])]),
        },
    )
    .expect("partial type check should skip unchanged impl method");
}

#[test]
fn partial_typecheck_can_skip_nested_members_in_type_and_impl_members() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Type {
                visibility: Visibility::Public,
                name: "PointType".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                parent: None,
                attributes: vec![],
                fields: vec![
                    Statement::Let {
                        name: "x".to_string(),
                        data_type: DataType::Unknown,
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
                    Statement::Let {
                        name: "broken".to_string(),
                        data_type: DataType::Unknown,
                        value: Some(Expression::Identifier(Identifier {
                            name: "missing".to_string(),
                            data_type: DataType::Unknown,
                            line: 0,
                            column: 0,
                        })),
                        is_constant: false,
                        is_mutable: false,
                        is_static: false,
                        visibility: Visibility::Public,
                        name_line: 1,
                        name_column: 1,
                    },
                ],
                line: 0,
                column: 0,
                end_line: 0,
                end_column: 0,
            },
            Statement::Impl {
                trait_name: None,
                type_name: "PointType".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                methods: vec![
                    Statement::Function {
                        name: "good".to_string(),
                        type_params: Vec::new(),
                        type_param_bounds: Vec::new(),
                        params: vec![],
                        body: vec![Statement::Return(Some(Expression::Literal {
                            lit: Literal::Int(1),
                            line: 0,
                            column: 0,
                        }))],
                        return_type: DataType::I64,
                        visibility: Visibility::Public,
                        is_method: true,
                        attributes: Vec::new(),
                        name_line: 0,
                        name_column: 0,
                    },
                    Statement::Function {
                        name: "bad".to_string(),
                        type_params: Vec::new(),
                        type_param_bounds: Vec::new(),
                        params: vec![],
                        body: vec![Statement::Return(Some(Expression::Identifier(
                            Identifier {
                                name: "missing".to_string(),
                                data_type: DataType::Unknown,
                                line: 0,
                                column: 0,
                            },
                        )))],
                        return_type: DataType::I64,
                        visibility: Visibility::Public,
                        is_method: true,
                        attributes: Vec::new(),
                        name_line: 0,
                        name_column: 0,
                    },
                ],
            },
        ],
    };

    check_program_types_partial_with_origins(
        &mut program,
        "",
        &[PathBuf::from("test.mire"), PathBuf::from("test.mire")],
        &HashMap::new(),
        &AnalysisSelection {
            statement_mask: vec![true, true],
            nested_statement_masks: HashMap::from([
                ("PointType".to_string(), vec![true, false]),
                ("impl::PointType".to_string(), vec![true, false]),
            ]),
        },
    )
    .expect("partial type check should skip unchanged nested members");

    let Statement::Type { fields, .. } = &program.statements[0] else {
        panic!("expected type");
    };
    let Statement::Let { data_type, .. } = &fields[0] else {
        panic!("expected typed field");
    };
    assert_eq!(*data_type, DataType::I64);
}

#[test]
fn dereference_of_reference_binding_recovers_pointed_type() {
    let source = "pub fn main: () {\n    set x = 1 :i64\n    set r = &x\n    set y = *r\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source).expect("type check must pass");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let {
        data_type,
        value:
            Some(Expression::Dereference {
                data_type: deref_type,
                ..
            }),
        ..
    } = &body[2]
    else {
        panic!("expected dereference binding");
    };
    assert_eq!(*deref_type, DataType::I64);
    assert_eq!(*data_type, DataType::I64);
}

#[test]
fn pipeline_closure_infers_vector_of_return_type() {
    let source = "pub fn main: () {\n    set nums = [1 2 3] :vec[i64]\n    set doubled = nums => (x => x * 2)\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source).expect("pipeline should type check");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let { data_type, .. } = &body[1] else {
        panic!("expected pipeline let");
    };
    assert_eq!(
        *data_type,
        DataType::Vector {
            element_type: Box::new(DataType::I64),
            dynamic: true,
        }
    );
}

#[test]
fn integer_literal_range_validation_does_not_scan_unrelated_scope_bindings() {
    let source = "pub fn main: () {\n    set tiny = 1 :i8\n    set big = 300 :i64\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source)
        .expect("unrelated i8 binding must not reject i64 literal");
}

#[test]
fn unimplemented_builtin_fallback_has_a_direct_type_error() {
    let source = "pub fn main: () { strings.concat() }\n";
    let mut program = parse(source).expect("source should parse");

    let error = check_program_types(&mut program, source)
        .expect_err("unimplemented builtin must not pass type checking");
    assert!(
        error.to_string().contains("strings.concat")
            && error.to_string().contains("no compiler lowering"),
        "expected a direct unsupported-builtin diagnostic, got: {error}"
    );
}

#[test]
fn loaded_function_can_override_an_unimplemented_builtin_name() {
    let source =
        "pub fn strings::concat: () :i64 { return 1 }\npub fn main: () { set result = strings::concat() }\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source)
        .expect("an explicitly defined function must take precedence over builtin fallback");
}

#[test]
fn binary_expression_ascription_survives_type_checking() {
    let source =
        "pub fn main: () {\n    set floating = 2.5 :f64\n    set narrowed = 1 + floating :i64\n}\n";
    let mut program = parse(source).expect("source should parse");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let {
        value:
            Some(Expression::BinaryOp {
                data_type: parsed_type,
                ..
            }),
        ..
    } = &body[1]
    else {
        panic!("expected parser to attach the explicit type to the binary expression");
    };
    assert_eq!(*parsed_type, DataType::I64);

    check_program_types(&mut program, source).expect("ascribed operand should type check");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let {
        data_type,
        value:
            Some(Expression::BinaryOp {
                data_type: expression_type,
                ..
            }),
        ..
    } = &body[1]
    else {
        panic!("expected binary expression binding");
    };
    assert_eq!(*expression_type, DataType::I64);
    assert_eq!(*data_type, DataType::I64);
}

#[test]
fn integer_xor_uses_operand_type_instead_of_a_boolean_parser_default() {
    let source = "pub fn main: () {\nset left = 6\nset right = 3\nset result = left ^ right\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source).expect("integer XOR should type check");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let { data_type, .. } = &body[2] else {
        panic!("expected XOR result binding");
    };
    assert_eq!(*data_type, DataType::I64);
}

#[test]
fn map_assignment_rejects_vector_values() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Let {
                name: "values".to_string(),
                data_type: DataType::Vector {
                    element_type: Box::new(DataType::I64),
                    dynamic: true,
                },
                value: Some(Expression::List {
                    elements: vec![
                        Expression::Literal {
                            lit: Literal::Int(1),
                            line: 0,
                            column: 0,
                        },
                        Expression::Literal {
                            lit: Literal::Int(2),
                            line: 0,
                            column: 0,
                        },
                        Expression::Literal {
                            lit: Literal::Int(3),
                            line: 0,
                            column: 0,
                        },
                    ],
                    element_type: DataType::I64,
                    data_type: DataType::Vector {
                        element_type: Box::new(DataType::I64),
                        dynamic: true,
                    },
                }),
                is_constant: false,
                is_mutable: false,
                is_static: false,
                visibility: Visibility::Public,
                name_line: 1,
                name_column: 1,
            },
            Statement::Let {
                name: "m".to_string(),
                data_type: DataType::Map {
                    key_type: Box::new(DataType::Str),
                    value_type: Box::new(DataType::I64),
                },
                value: Some(Expression::Identifier(Identifier {
                    name: "values".to_string(),
                    data_type: DataType::Unknown,
                    line: 0,
                    column: 0,
                })),
                is_constant: false,
                is_mutable: false,
                is_static: false,
                visibility: Visibility::Public,
                name_line: 1,
                name_column: 1,
            },
        ],
    };

    let err = check_program_types(&mut program, "").expect_err("must reject vec -> map");
    let msg = err.to_string();
    assert!(
        msg.to_lowercase().contains("vec") && msg.to_lowercase().contains("map"),
        "unexpected error: {msg}"
    );
}

#[test]
fn typed_struct_parameters_can_dispatch_instance_methods() {
    let source = "struct Counter {\n    value :i64\n}\n\nimpl Counter {\n    fn get: (self) :i64 {\n        return self.value\n    }\n}\n\nfn read_counter: (counter :Counter) :i64 {\n    return counter.get()\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source)
        .expect("typed struct parameter should preserve concrete method dispatch");
}

#[test]
fn unify_types_is_order_independent_for_reference_and_value_pairs() {
    assert_eq!(
        super::TypeChecker::unify_types(
            &DataType::Ref {
                inner: Box::new(DataType::I64),
            },
            &DataType::I64,
        )
        .expect("ref + value should unify"),
        DataType::I64
    );
    assert_eq!(
        super::TypeChecker::unify_types(
            &DataType::I64,
            &DataType::Ref {
                inner: Box::new(DataType::I64),
            },
        )
        .expect("value + ref should unify"),
        DataType::I64
    );
}

#[test]
fn mutable_reference_expectation_rejects_shared_reference_argument() {
    let mut program = Program {
        file_attributes: vec![],
        annotations: vec![],
        statements: vec![
            Statement::Function {
                name: "bump".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                params: vec![(
                    "value".to_string(),
                    DataType::RefMut {
                        inner: Box::new(DataType::I64),
                    },
                )],
                body: vec![],
                return_type: DataType::None,
                visibility: Visibility::Public,
                is_method: false,
                attributes: Vec::new(),
                name_line: 0,
                name_column: 0,
            },
            Statement::Function {
                name: "main".to_string(),
                type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                params: vec![],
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
                    Statement::Let {
                        name: "shared".to_string(),
                        data_type: DataType::Unknown,
                        value: Some(Expression::Reference {
                            expr: Box::new(Expression::Identifier(Identifier {
                                name: "x".to_string(),
                                data_type: DataType::Unknown,
                                line: 0,
                                column: 0,
                            })),
                            is_mutable: false,
                            data_type: DataType::Unknown,
                            referenced_type: DataType::Unknown,
                        }),
                        is_constant: false,
                        is_mutable: false,
                        is_static: false,
                        visibility: Visibility::Public,
                        name_line: 1,
                        name_column: 1,
                    },
                    Statement::Expression(Expression::Call {
                        name: "bump".to_string(),
                        name_line: 0,
                        name_column: 0,
                        args: vec![Expression::Identifier(Identifier {
                            name: "shared".to_string(),
                            data_type: DataType::Unknown,
                            line: 0,
                            column: 0,
                        })],
                        type_args: Vec::new(),
                        data_type: DataType::Unknown,
                    }),
                ],
                return_type: DataType::None,
                visibility: Visibility::Public,
                is_method: false,
                attributes: Vec::new(),
                name_line: 0,
                name_column: 0,
            },
        ],
    };

    let err = check_program_types(&mut program, "")
        .expect_err("shared ref should not satisfy &mut parameter");
    assert!(
        err.to_string()
            .contains("Function 'bump' argument 1 expects")
    );
    assert!(err.to_string().contains("RefMut"));
}

#[test]
fn mutable_binding_reference_is_inferred_as_refmut() {
    let source = "pub fn main: () {\n    set x = 1 :i64 mut\n    set r = &x\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source).expect("type check should pass");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let { data_type, .. } = &body[1] else {
        panic!("expected second let");
    };
    assert!(matches!(data_type, DataType::RefMut { .. }));
}

#[test]
fn immutable_binding_reference_is_inferred_as_shared_ref() {
    let source = "pub fn main: () {\n    set x = 1 :i64\n    set r = &x\n}\n";
    let mut program = parse(source).expect("source should parse");

    check_program_types(&mut program, source).expect("type check should pass");

    let Statement::Function { body, .. } = &program.statements[0] else {
        panic!("expected function");
    };
    let Statement::Let { data_type, .. } = &body[1] else {
        panic!("expected second let");
    };
    assert!(matches!(data_type, DataType::Ref { .. }));
}

#[test]
fn explicit_mut_reference_rejected_for_immutable_binding() {
    let source = "pub fn main: () {\n    set x = 1 :i64\n    set r = &mut x\n}\n";
    let mut program = parse(source).expect("source should parse");
    let err = check_program_types(&mut program, source)
        .expect_err("immutable binding cannot produce mutable reference");
    assert!(
        err.to_string()
            .contains("Cannot take mutable reference from immutable target")
    );
}

#[test]
fn type_checker_source_context_does_not_leak_between_runs() {
    let source_a = "pub fn main: () {\n    use dasu(missing_a)\n}\n";
    let mut program_a = parse(source_a).expect("source A should parse");
    let err_a = check_program_types(&mut program_a, source_a).expect_err("A must fail");
    assert_eq!(err_a.source(), Some(&source_a.to_string()));

    let source_b = "pub fn main: () {\n    use dasu(missing_b)\n}\n";
    let mut program_b = parse(source_b).expect("source B should parse");
    let err_b = check_program_types(&mut program_b, source_b).expect_err("B must fail");
    assert_eq!(err_b.source(), Some(&source_b.to_string()));
    assert_ne!(err_a.source(), err_b.source());
}

#[test]
fn type_checker_uses_file_source_from_origins_without_global_state() {
    let source = "pub fn main: () {\n    use dasu(missing_file)\n}\n";
    let mut program = parse(source).expect("source should parse");
    let file = PathBuf::from("prototype_typeck_context.mire");
    let origins = vec![file.clone()];
    let mut sources = HashMap::new();
    sources.insert(file.clone(), source.to_string());

    let err = check_program_types_with_origins(&mut program, "", &origins, &sources)
        .expect_err("must fail and attach origin source");
    assert_eq!(
        err.filename().map(String::as_str),
        Some("prototype_typeck_context.mire")
    );
    assert_eq!(err.source(), Some(&source.to_string()));
}

#[test]
fn rejects_reassignment_to_constant() {
    let source = "pub fn main: () {\ncons X = 5 :i64\nset X = 10\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    let err = check_program_types(&mut program, source)
        .expect_err("reassignment to constant should fail");
    assert!(
        err.diagnostic()
            .message
            .contains("Cannot reassign constant"),
        "error should mention constant: {}",
        err.diagnostic().message
    );
}

#[test]
fn allows_read_of_constant() {
    let source = "pub fn main: () {\ncons X = 5 :i64\nuse dasu(str(X))\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    check_program_types(&mut program, source).expect("reading a constant should pass");
}

// ── A bare `return` in a function that declares a value ───────────────
//
// unify_types treats DataType::None as "no constraint, adopt the other side",
// which is what statement inference wants and what a return must not get: it
// made `return` with no operand legal in a `:u8` function. The function was then
// emitted with a void terminator against an i8 signature, and the only
// complaint came out of llc with no source location and nothing pointing at the
// return. The void case has to keep working, or every early exit breaks.

#[test]
fn rejects_bare_return_in_a_function_that_returns_a_value() {
    let source = "pub fn f: () :u8 {\nreturn\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    let err = check_program_types(&mut program, source)
        .expect_err("a bare return in a value-returning function should fail");
    assert!(
        err.diagnostic().message.contains("needs a value"),
        "error should say the return needs a value: {}",
        err.diagnostic().message
    );
}

#[test]
fn bare_return_stays_legal_in_a_void_function() {
    let source = "pub fn f: () {\nreturn\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    check_program_types(&mut program, source).expect("a bare return in a void function is fine");
}

#[test]
fn bare_return_stays_legal_in_a_conditional_void_path() {
    // The shape an early exit actually takes: one branch leaves, the other
    // falls through. Only the value-returning version of this is an error.
    let source = "pub fn f: (stop :bool) {\nif stop { return }\nuse dasu(str(1))\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    check_program_types(&mut program, source).expect("an early return in a void function is fine");
}

#[test]
fn rejects_bare_return_in_a_conditional_value_path() {
    let source = "pub fn f: (stop :bool) :i64 {\nif stop { return }\nreturn 0 :i64\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    let err = check_program_types(&mut program, source)
        .expect_err("the bare return is still wrong inside a branch");
    assert!(
        err.diagnostic().message.contains("needs a value"),
        "error should say the return needs a value: {}",
        err.diagnostic().message
    );
}

#[test]
fn a_return_with_a_value_is_unaffected() {
    let source = "pub fn f: (v :i64) :i64 {\nreturn v\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    check_program_types(&mut program, source).expect("returning a value is fine");
}

// ── Conflicting `extern fn` declarations ──────────────────────────────
//
// The function table keys by name, so two packages that declare the same C
// symbol with different Mire types silently overwrite each other. The first
// declaration loaded used to lose, and the second package was type-checked
// against a prototype it never wrote: a `ptr` return became `&str`, and a
// pointer comparison then failed with "cannot compare Ref with I64" pointing
// at the innocent call site. The conflict has to be reported at the second
// declaration instead.

#[test]
fn rejects_extern_redeclaration_with_a_different_signature() {
    let source = "extern fn pal_env_get: (name: &str) :ptr lib \"c\"\nextern fn pal_env_get: (name: &str) :&str lib \"c\"\n\npub fn main: () {\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    let err = check_program_types(&mut program, source)
        .expect_err("conflicting extern declarations must be rejected");
    let message = err.diagnostic().message.clone();
    assert!(
        message.contains("pal_env_get") && message.contains("different signature"),
        "error should name the symbol and the conflict: {message}"
    );
}

#[test]
fn accepts_identical_extern_redeclaration() {
    let source = "extern fn rt_dup_ok: (a: i64) :i64 lib \"c\"\nextern fn rt_dup_ok: (a: i64) :i64 lib \"c\"\n\npub fn main: () {\n}\n";
    let mut program = parse(source).expect("parse should succeed");
    check_program_types(&mut program, source)
        .expect("identical redeclarations are the same prototype and must pass");
}
