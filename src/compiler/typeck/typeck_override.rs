//! The replacement of a method of the parent, and the call to it.
//!
//! A type that extends another inherits its methods. A method of the child
//! that has the same name as a method of the parent replaces it, and it has
//! to say so: `override fn speak: (self) :str`. The signature has to be the
//! one of the parent, exactly: the two methods are the same method seen from
//! two types.
//!
//! The implementation of the child reaches the one of the parent with
//! `super.method()`.

use std::collections::HashSet;

use super::{FunctionSig, TypeChecker};
use crate::error::{Result, type_error_at_span};
use crate::parser::ast::{DataType, Statement};

/// The method of the parent that `super.method()` reaches.
pub(super) struct SuperMethod {
    /// The signature of the method.
    pub sig: FunctionSig,
}

impl TypeChecker {
    /// The chain of parents of a type, from the closest one to the farthest.
    ///
    /// The chain of a type that does not extend another is empty.
    pub(super) fn parent_chain(&self, type_name: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut current = Some(type_name.to_string());
        while let Some(name) = current {
            let (base, _) = Self::split_nominal_type_args(&name);
            let base = base.to_string();
            if !seen.insert(base.clone()) {
                break;
            }
            let Some(class) = self.classes.get(&base) else {
                break;
            };
            let Some(parent) = class.parent.clone() else {
                break;
            };
            chain.push(parent.clone());
            current = Some(parent);
        }
        chain
    }

    /// The parent of a type, if it has one.
    pub(super) fn parent_of(&self, type_name: &str) -> Option<String> {
        self.parent_chain(type_name).into_iter().next()
    }

    /// Checks that the methods that replace a method of the parent say so,
    /// and that their signature is the one of the parent.
    ///
    /// The check is about the methods of a type (`impl Child`), not about the
    /// methods of a skill: a skill does not inherit the methods of a type.
    pub(super) fn validate_overrides(
        &self,
        trait_name: &Option<String>,
        type_name: &str,
        methods: &[Statement],
    ) -> Result<()> {
        let parent = self.parent_of(type_name);
        for method in methods {
            let Statement::Function {
                name,
                params,
                return_type,
                is_override,
                name_line,
                name_column,
                ..
            } = method
            else {
                continue;
            };
            let method_name = crate::canonical_fn_name(name);
            let parent_method = parent.as_ref().and_then(|parent_name| {
                self.functions
                    .get(&format!("{}.{}", parent_name, method_name))
                    .map(|sig| (parent_name.clone(), sig))
            });

            if *is_override {
                if trait_name.is_some() {
                    return Err(type_error_at_span(
                        crate::error::Span::new(*name_line, *name_column),
                        format!(
                            "Method '{}' is marked 'override', but an implementation of a skill does not replace a method of a parent",
                            method_name
                        ),
                    ));
                }
                let Some((parent_name, parent_sig)) = parent_method else {
                    return Err(type_error_at_span(
                        crate::error::Span::new(*name_line, *name_column),
                        match &parent {
                            Some(parent_name) => format!(
                                "Method '{}' is marked 'override', but the parent '{}' has no method '{}'",
                                method_name, parent_name, method_name
                            ),
                            None => format!(
                                "Method '{}' is marked 'override', but the type has no parent to override",
                                method_name
                            ),
                        },
                    ));
                };
                self.check_override_signature(
                    &method_name,
                    &parent_name,
                    parent_sig,
                    params,
                    return_type,
                    *name_line,
                    *name_column,
                )?;
            } else if let Some((parent_name, _)) = parent_method {
                return Err(type_error_at_span(
                    crate::error::Span::new(*name_line, *name_column),
                    format!(
                        "Method '{}' of '{}' replaces the method of the parent '{}': mark it with 'override'",
                        method_name, type_name, parent_name
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Checks that the method that replaces a method of the parent has the
    /// same signature: the same parameters and the same answer.
    ///
    /// The receiver is not compared: it is the object the method is called
    /// on, and it is the type of the child in one and of the parent in the
    /// other.
    fn check_override_signature(
        &self,
        method_name: &str,
        parent_name: &str,
        parent_sig: &FunctionSig,
        params: &[(String, crate::parser::ast::DataType)],
        return_type: &crate::parser::ast::DataType,
        line: usize,
        column: usize,
    ) -> Result<()> {
        let parent_params: Vec<&DataType> = parent_sig.params.iter().skip(1).collect();
        let own_params: Vec<&DataType> = params.iter().skip(1).map(|(_, t)| t).collect();
        let params_match = parent_params.len() == own_params.len()
            && parent_params
                .iter()
                .zip(own_params.iter())
                .all(|(expected, actual)| expected == actual);
        if !params_match {
            return Err(type_error_at_span(
                crate::error::Span::new(line, column),
                format!(
                    "Method '{}' does not have the signature of the method it replaces: the parent '{}' declares it with {} parameter(s), the child declares it with {}",
                    method_name,
                    parent_name,
                    parent_params.len(),
                    own_params.len()
                ),
            ));
        }
        if parent_sig.return_type != *return_type {
            return Err(type_error_at_span(
                crate::error::Span::new(line, column),
                format!(
                    "Method '{}' does not have the signature of the method it replaces: the parent '{}' answers {:?}, the child answers {:?}",
                    method_name, parent_name, parent_sig.return_type, return_type
                ),
            ));
        }
        Ok(())
    }

    /// The method that `super.method()` reaches.
    ///
    /// In an implementation of a type the parent is the type the child
    /// extends, and the method is the one of the parent. In an implementation
    /// of a skill the parent is the skill the implementation belongs to, and
    /// the method is the one the skill declares: the implementation of the
    /// child has to answer it too.
    pub(super) fn resolve_super_method(&self, method_name: &str) -> Result<Option<SuperMethod>> {
        let Some(type_name) = self.impl_self_name.clone() else {
            return Ok(None);
        };
        let (type_base, _) = Self::split_nominal_type_args(&type_name);
        let type_base = type_base.to_string();

        if let Some(skill_name) = self.impl_trait_name.clone() {
            let Some(skill) = self.traits.get(&skill_name) else {
                return Ok(None);
            };
            let Some(parent_skill) = skill.parent.clone() else {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Skill '{}' has no parent: 'super' reaches the methods of the parent skill",
                        skill_name
                    ),
                ));
            };
            let Some(parent_sig) = self.traits.get(&parent_skill) else {
                return Err(type_error_at_span(
                    self.current_span,
                    format!("Skill '{}' is not known", parent_skill),
                ));
            };
            let Some(method) = parent_sig.methods.iter().find(|m| m.name == method_name) else {
                return Err(type_error_at_span(
                    self.current_span,
                    format!(
                        "Skill '{}' has no method '{}' to reach with 'super'",
                        parent_skill, method_name
                    ),
                ));
            };
            let mut params = method.params.clone();
            if let Some((_, self_ty)) = params.iter_mut().find(|(name, _)| name == "self") {
                *self_ty = DataType::StructNamed(type_base.clone());
            }
            return Ok(Some(SuperMethod {
                sig: FunctionSig {
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: params.into_iter().map(|(_, t)| t).collect(),
                    return_type: method.return_type.clone(),
                },
            }));
        }

        let Some(parent_name) = self.parent_of(&type_base) else {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Type '{}' has no parent: 'super' reaches the methods of the parent type",
                    type_base
                ),
            ));
        };
        let Some(sig) = self
            .functions
            .get(&format!("{}.{}", parent_name, method_name))
        else {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Parent '{}' has no method '{}' to reach with 'super'",
                    parent_name, method_name
                ),
            ));
        };
        Ok(Some(SuperMethod { sig: sig.clone() }))
    }
}
