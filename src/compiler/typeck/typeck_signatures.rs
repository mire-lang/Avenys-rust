use std::collections::HashMap;

use crate::canonical_fn_name;
use crate::error::diagnostic::DiagnosticCode;
use crate::error::{Result, Span, type_error_code_at_span};
use crate::parser::ast::{DataType, Expression, Statement};

use crate::compiler::typeck::{
    ClassFieldSig, ClassSig, EnumVariantSig, FunctionSig, TraitSig, TypeChecker,
};

impl TypeChecker {
    /// Reject two `extern fn` declarations of the same name with different
    /// types.
    ///
    /// The compiler keeps one signature per function name, so when two loaded
    /// modules declare the same C symbol with different types the later
    /// declaration silently wins and the other module is type-checked against a
    /// prototype it never wrote. The resulting error points at an innocent call
    /// site ("cannot compare Ref with I64") instead of at the two declarations
    /// that disagree. Report the conflict where it is introduced.
    ///
    /// Identical redeclarations are allowed: the same header-like module can be
    /// reached through more than one `load` path.
    fn reject_conflicting_extern_declarations(&self, statements: &[Statement]) -> Result<()> {
        struct Decl<'a> {
            params: &'a [(String, DataType)],
            return_type: &'a DataType,
            line: usize,
            column: usize,
        }

        let mut seen: HashMap<String, Decl<'_>> = HashMap::new();
        for statement in statements {
            let Statement::ExternFunction {
                name,
                params,
                return_type,
                line,
                column,
                ..
            } = statement
            else {
                continue;
            };
            let key = canonical_fn_name(name);
            match seen.get(&key) {
                Some(previous) => {
                    let previous_params: Vec<&DataType> =
                        previous.params.iter().map(|(_, ty)| ty).collect();
                    let params_now: Vec<&DataType> = params.iter().map(|(_, ty)| ty).collect();
                    if previous_params != params_now || previous.return_type != return_type {
                        return Err(type_error_code_at_span(
                            Span::new(*line, *column),
                            DiagnosticCode::E0005,
                            format!(
                                "extern function '{name}' is declared again with a different signature (first declared at line {}, column {}); one C symbol can only have one type",
                                previous.line, previous.column
                            ),
                        ));
                    }
                }
                None => {
                    seen.insert(
                        key,
                        Decl {
                            params,
                            return_type,
                            line: *line,
                            column: *column,
                        },
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn collect_function_signatures(&mut self, statements: &[Statement]) -> Result<()> {
        self.reject_conflicting_extern_declarations(statements)?;
        for (index, statement) in statements.iter().enumerate() {
            match statement {
                Statement::Function {
                    name,
                    type_params,
                    type_param_bounds,
                    params,
                    return_type,
                    ..
                } => {
                    let key = canonical_fn_name(name);
                    self.record_function_origin(&key, index);
                    self.functions.insert(
                        key,
                        FunctionSig {
                            type_params: type_params.clone(),
                            type_param_bounds: type_param_bounds.clone(),
                            params: params.iter().map(|(_, t)| t.clone()).collect(),
                            return_type: return_type.clone(),
                        },
                    );
                }
                Statement::ExternFunction {
                    name,
                    params,
                    return_type,
                    ..
                } => {
                    let key = canonical_fn_name(name);
                    self.extern_declared_fns.insert(key.clone());
                    self.functions.insert(
                        key,
                        FunctionSig {
                            type_params: Vec::new(),
                            type_param_bounds: Vec::new(),
                            params: params.iter().map(|(_, t)| t.clone()).collect(),
                            return_type: return_type.clone(),
                        },
                    );
                }
                Statement::Impl {
                    trait_name,
                    type_name,
                    methods,
                    ..
                } => {
                    if let Some(trait_name) = trait_name {
                        self.impl_traits
                            .entry(type_name.clone())
                            .or_default()
                            .insert(trait_name.clone());
                    }
                    for method in methods {
                        if let Statement::Function {
                            name,
                            params,
                            return_type,
                            ..
                        } = method
                        {
                            let mut full_params = params.clone();
                            if let Some((_, self_ty)) =
                                full_params.iter_mut().find(|(param, _)| param == "self")
                            {
                                let (base, _) = TypeChecker::split_nominal_type_args(type_name);
                                let is_enum = self
                                    .enum_variants
                                    .keys()
                                    .any(|k| k.starts_with(&format!("{}.", base)));
                                let owner = if is_enum {
                                    DataType::EnumNamed(type_name.to_string())
                                } else {
                                    DataType::StructNamed(type_name.to_string())
                                };
                                // `self mut` keeps the marker of the mutable
                                // receiver and only fills in the type of the
                                // object it points to.
                                let is_mut_receiver = matches!(self_ty, DataType::RefMut { .. });
                                *self_ty = if is_mut_receiver {
                                    DataType::RefMut {
                                        inner: Box::new(owner),
                                    }
                                } else {
                                    owner
                                };
                            }
                            // The method may be spelled with the hierarchical
                            // separator (`pub fn is::some`), while a call site
                            // always arrives dotted (`value.is.some`). Both the
                            // table and the lookup use the dotted form.
                            let method_name = canonical_fn_name(name);
                            let key = if let Some(trait_name) = trait_name {
                                format!("{}::{}::{}", trait_name, type_name, method_name)
                            } else {
                                format!("{}.{}", type_name, method_name)
                            };
                            self.functions.insert(
                                key,
                                FunctionSig {
                                    type_params: Vec::new(),
                                    type_param_bounds: Vec::new(),
                                    params: full_params.iter().map(|(_, t)| t.clone()).collect(),
                                    return_type: return_type.clone(),
                                },
                            );
                        }
                    }
                    self.collect_function_signatures(methods)?;
                }
                Statement::Module { .. } => {} // Module declarations don't contain functions
                Statement::Skill {
                    name,
                    methods,
                    type_params,
                    parent,
                    ..
                } => {
                    self.traits.insert(
                        name.clone(),
                        TraitSig {
                            type_params: type_params.clone(),
                            methods: methods.clone(),
                            parent: parent.clone(),
                        },
                    );
                }
                Statement::Type {
                    name,
                    type_params,
                    type_param_bounds,
                    parent,
                    fields,
                    ..
                } => {
                    let type_fields = fields
                        .iter()
                        .filter_map(|statement| match statement {
                            Statement::Let {
                                name,
                                data_type,
                                value,
                                visibility,
                                ..
                            } => Some(ClassFieldSig {
                                name: name.clone(),
                                data_type: data_type.clone(),
                                has_default: value.is_some(),
                                visibility: *visibility,
                            }),
                            _ => None,
                        })
                        .collect();
                    self.classes.insert(
                        name.clone(),
                        ClassSig {
                            type_params: type_params.clone(),
                            type_param_bounds: type_param_bounds.clone(),
                            parent: parent.clone(),
                            fields: type_fields,
                            origin: self.statement_origins.get(index).cloned(),
                        },
                    );
                    self.collect_function_signatures(fields)?
                }
                Statement::Enum {
                    name,
                    type_params,
                    type_param_bounds,
                    variants,
                    ..
                } => {
                    for variant in variants {
                        let full_name = format!("{}.{}", name, variant.name);
                        self.enum_variants.insert(
                            full_name,
                            EnumVariantSig {
                                type_params: type_params.clone(),
                                type_param_bounds: type_param_bounds.clone(),
                                payload_names: variant.payload_names.clone(),
                                payload_types: variant.data_types.clone(),
                            },
                        );
                    }
                    self.insert_var(name.clone(), DataType::EnumNamed(name.clone()), true);
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn collect_function_return_signatures(
        &mut self,
        statements: &[Statement],
    ) -> Result<()> {
        for statement in statements {
            match statement {
                Statement::Function {
                    name,
                    return_type,
                    body,
                    ..
                } => {
                    if *return_type == DataType::Function
                        && let Some(sig) = self.infer_returned_function_signature(body)
                    {
                        self.function_return_signatures
                            .insert(canonical_fn_name(name), sig);
                    }
                }
                Statement::Impl {
                    trait_name,
                    type_name,
                    methods,
                    ..
                } => {
                    for method in methods {
                        if let Statement::Function {
                            name,
                            return_type,
                            body,
                            ..
                        } = method
                            && *return_type == DataType::Function
                            && let Some(sig) = self.infer_returned_function_signature(body)
                        {
                            let method_name = canonical_fn_name(name);
                            let key = if let Some(trait_name) = trait_name {
                                format!("{}::{}::{}", trait_name, type_name, method_name)
                            } else {
                                format!("{}.{}", type_name, method_name)
                            };
                            self.function_return_signatures.insert(key, sig);
                        }
                    }
                    self.collect_function_return_signatures(methods)?;
                }
                Statement::Module { .. } => {} // Module declarations don't contain functions
                Statement::Type { fields, .. } => {
                    self.collect_function_return_signatures(fields)?
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn infer_returned_function_signature(&self, body: &[Statement]) -> Option<FunctionSig> {
        body.iter().find_map(|statement| match statement {
            Statement::Return(Some(Expression::Identifier(ident))) => {
                self.functions.get(&ident.name).cloned().or_else(|| {
                    let mut stripped = ident.name.clone();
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
            }
            _ => None,
        })
    }
}
