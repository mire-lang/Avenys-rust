mod typeck_check_expression;
mod typeck_closures;
mod typeck_enums;
mod typeck_expressions;
mod typeck_ffi;
mod typeck_generics;
mod typeck_iteration;
mod typeck_override;
mod typeck_resolve;
mod typeck_returns;
mod typeck_scope;
mod typeck_signatures;
mod typeck_skill_generics;
mod typeck_statements;
mod typeck_threads;
mod typeck_type_parsing;
mod typeck_types;
mod typeck_validate;
mod typeck_visibility;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::avens::{SecurityConfig, SecurityMode};

use self::typeck_returns::{implicit_return_expression_mut, statements_contain_explicit_return};
use crate::canonical_fn_name;
use crate::compiler::{AnalysisSelection, location};
use crate::error::diagnostic::DiagnosticCode;
use crate::error::{MireError, Result, type_error_at_span, type_error_code_at_span};
use crate::incremental::analysis_unit_key;
use crate::parser::ast::{
    AssignmentTarget, DataType, Expression, Identifier, Literal, Program, Statement, TraitMethodSig,
    Visibility,
};
#[cfg(test)]
#[path = "typeck_tests.rs"]
mod tests;
#[derive(Debug, Clone)]
struct FunctionSig {
    type_params: Vec<String>,
    type_param_bounds: Vec<(String, Vec<String>)>,
    params: Vec<DataType>,
    return_type: DataType,
}

#[derive(Debug, Clone)]
struct ClassFieldSig {
    name: String,
    data_type: DataType,
    has_default: bool,
    /// Who sees the field: every module, or only the one that declares the
    /// type. A field that says nothing is private.
    visibility: Visibility,
}

#[derive(Debug, Clone)]
struct ClassSig {
    type_params: Vec<String>,
    type_param_bounds: Vec<(String, Vec<String>)>,
    parent: Option<String>,
    fields: Vec<ClassFieldSig>,
    /// The file the type was declared in. A private field is visible from
    /// that file only.
    origin: Option<String>,
}

#[derive(Debug, Clone)]
struct EnumVariantSig {
    type_params: Vec<String>,
    type_param_bounds: Vec<(String, Vec<String>)>,
    payload_names: Vec<String>,
    payload_types: Vec<DataType>,
}

#[derive(Debug, Clone)]
struct TraitSig {
    /// The type arguments of the skill: `skill Iterable[Item]`.
    type_params: Vec<String>,
    methods: Vec<TraitMethodSig>,
    /// The skill this one extends: `skill Detailed super Describable`.
    parent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MethodKind {
    Instance,
    Associated,
}

pub fn check_program_types(program: &mut Program, source: &str) -> Result<()> {
    let mut checker = TypeChecker::new(source);
    checker.collect_load_local_modules(&program.statements);
    checker
        .collect_function_signatures(&program.statements)
        .map_err(|err| checker.attach_current_context(err))?;
    checker
        .collect_function_return_signatures(&program.statements)
        .map_err(|err| checker.attach_current_context(err))?;
    checker.check_top_level_statements(&mut program.statements)
}

pub fn check_program_types_with_origins(
    program: &mut Program,
    source: &str,
    statement_origins: &[PathBuf],
    sources: &HashMap<PathBuf, String>,
) -> Result<()> {
    check_program_types_partial_with_origins(
        program,
        source,
        statement_origins,
        sources,
        &AnalysisSelection::full(program),
    )
}

pub fn check_program_types_partial_with_origins(
    program: &mut Program,
    source: &str,
    statement_origins: &[PathBuf],
    sources: &HashMap<PathBuf, String>,
    selection: &AnalysisSelection,
) -> Result<()> {
    let mut checker = TypeChecker::new(source);
    checker.collect_load_local_modules(&program.statements);
    checker.statement_origins = statement_origins
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    checker.sources_by_filename = sources
        .iter()
        .map(|(path, source)| (path.display().to_string(), source.clone()))
        .collect();
    checker.nested_statement_masks = selection.nested_statement_masks.clone();
    checker
        .collect_function_signatures(&program.statements)
        .map_err(|err| checker.attach_current_context(err))?;
    checker
        .collect_function_return_signatures(&program.statements)
        .map_err(|err| checker.attach_current_context(err))?;
    if selection.statement_mask.iter().any(|checked| !checked) {
        checker.collect_global_bindings(&program.statements, &selection.statement_mask);
    }
    checker.check_selected_top_level_statements(&mut program.statements, &selection.statement_mask)
}

struct TypeChecker {
    scopes: Vec<HashMap<String, (DataType, bool)>>,
    struct_scopes: Vec<HashMap<String, String>>,
    ref_scopes: Vec<HashMap<String, DataType>>,
    function_alias_scopes: Vec<HashMap<String, String>>,
    function_value_sig_scopes: Vec<HashMap<String, FunctionSig>>,
    functions: HashMap<String, FunctionSig>,
    function_origins: HashMap<String, String>,
    function_return_signatures: HashMap<String, FunctionSig>,
    classes: HashMap<String, ClassSig>,
    enum_variants: HashMap<String, EnumVariantSig>,
    traits: HashMap<String, TraitSig>,
    impl_traits: HashMap<String, HashSet<String>>,
    builtin_returns: HashMap<String, DataType>,
    return_type_stack: Vec<DataType>,
    impl_self_type: Option<DataType>,
    impl_self_name: Option<String>,
    /// The skill of the implementation being checked, when the implementation
    /// is of a skill (`impl Printable for Point`).
    impl_trait_name: Option<String>,
    impl_type_params: Vec<String>,
    current_function_type_params: Vec<String>,
    current_function_type_bounds: Vec<(String, Vec<String>)>,
    statement_origins: Vec<String>,
    sources_by_filename: HashMap<String, String>,
    base_source: Option<String>,
    current_filename: Option<String>,
    current_span: crate::error::Span,
    current_top_level_index: Option<usize>,
    current_top_level_key: Option<String>,
    nested_statement_masks: HashMap<String, Vec<bool>>,
    load_local_modules: HashSet<String>,
    in_use_macro: bool,
    in_macro_call: bool,
    in_macro_definition: bool,
    macro_names: HashSet<String>,
    allowed_builtins: Option<HashSet<String>>,
    security_config: Option<SecurityConfig>,
    extern_fn_names: HashSet<String>,
    /// The `extern fn` declarations of the program. An extern function has no
    /// environment pointer, so it cannot be carried by a function value.
    extern_declared_fns: HashSet<String>,
    constant_scopes: Vec<HashSet<String>>,
}

impl TypeChecker {
    /// The skills of the language items.
    ///
    /// An operator is the call of a method of a skill, and the skills of the
    /// operators are known to the compiler. A program may implement one of
    /// them for its own types without declaring the skill first, which is
    /// what makes `impl Add for Point` enough to give `Point` an addition.
    ///
    /// The other operand and the result are written without a type: the
    /// implementation of the skill fixes them to the type that implements it,
    /// the way `Self` does in the other languages.
    fn lang_item_skills() -> HashMap<String, TraitSig> {
        let mut skills = HashMap::new();
        for (skill, method) in crate::types::lang_items::LANG_ITEM_SKILLS {
            skills.insert(
                (*skill).to_string(),
                TraitSig {
                    type_params: Vec::new(),
                    methods: vec![TraitMethodSig {
                        name: (*method).to_string(),
                        params: vec![
                            ("self".to_string(), DataType::Unknown),
                            ("other".to_string(), DataType::Unknown),
                        ],
                        return_type: DataType::Unknown,
                    }],
                    parent: None,
                },
            );
        }
        skills
    }

    /// The skills of iteration: `Iterator` and `Iterable`.
    ///
    /// The compiler knows them, the way it knows the skills of the operators,
    /// so a program does not declare them before implementing them. The type
    /// argument of both is the item the iteration yields.
    ///
    /// `Iterator` advances a cursor: `next` takes the cursor mutably and
    /// answers `some(item)` while there is an item left, and `none` when the
    /// cursor is exhausted. `Iterable` hands out a cursor: `iter` takes the
    /// collection by itself and answers the cursor.
    fn iteration_skills() -> HashMap<String, TraitSig> {
        let mut skills = HashMap::new();
        for (skill, methods) in crate::types::iteration::iteration_skills() {
            skills.insert(
                skill.to_string(),
                TraitSig {
                    type_params: vec![crate::types::iteration::ITEM.to_string()],
                    methods,
                    parent: None,
                },
            );
        }
        skills
    }

    fn new(source: &str) -> Self {
        let mut ctx = Self {
            scopes: vec![HashMap::new()],
            struct_scopes: vec![HashMap::new()],
            ref_scopes: vec![HashMap::new()],
            function_alias_scopes: vec![HashMap::new()],
            function_value_sig_scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            function_origins: HashMap::new(),
            function_return_signatures: HashMap::new(),
            classes: HashMap::new(),
            enum_variants: HashMap::new(),
            traits: {
                let mut skills = Self::lang_item_skills();
                skills.extend(Self::iteration_skills());
                skills
            },
            impl_traits: HashMap::new(),
            builtin_returns: crate::builtins::default_builtin_returns(),
            return_type_stack: Vec::new(),
            impl_self_type: None,
            impl_self_name: None,
            impl_trait_name: None,
            impl_type_params: Vec::new(),
            current_function_type_params: Vec::new(),
            current_function_type_bounds: Vec::new(),
            statement_origins: Vec::new(),
            sources_by_filename: HashMap::new(),
            base_source: (!source.is_empty()).then(|| source.to_string()),
            current_filename: None,
            current_span: crate::error::Span::new(1, 1),
            current_top_level_index: None,
            current_top_level_key: None,
            nested_statement_masks: HashMap::new(),
            load_local_modules: HashSet::new(),
            in_use_macro: false,
            in_macro_call: false,
            in_macro_definition: false,
            macro_names: HashSet::new(),
            allowed_builtins: Self::load_allowed_builtins(),
            security_config: Self::load_security_config(),
            extern_fn_names: HashSet::new(),
            extern_declared_fns: HashSet::new(),
            constant_scopes: vec![HashSet::new()],
        };
        // PAL panic functions are always available without requiring
        // `load mire::aux::pal`. They are used by the compiler for unreachable
        // code paths and by test infrastructure.
        //
        // The names are the canonical ones: the platform layer lives in Mire
        // under `mire::aux::pal`, and a macro that reaches for the panic hook
        // names it by that path. The short spelling is the one the module
        // answers under when it keeps the `pal` namespace, so both are
        // registered.
        for name in ["pal.assert.fail", "mire.aux.pal.assert.fail"] {
            ctx.functions.insert(
                name.to_string(),
                FunctionSig {
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![DataType::Str],
                    return_type: DataType::None,
                },
            );
        }
        for name in ["pal.panic.loc", "mire.aux.pal.panic.loc"] {
            ctx.functions.insert(
                name.to_string(),
                FunctionSig {
                    type_params: Vec::new(),
                    type_param_bounds: Vec::new(),
                    params: vec![DataType::Str, DataType::I64, DataType::I64, DataType::Str],
                    return_type: DataType::None,
                },
            );
        }
        ctx
    }

    /// Loads the `[builtins]` allowlist from the project's owl.toml.
    /// When `enabled = true` and `allow` is set, only those builtins are
    /// permitted; everything else is rejected at call sites. When the section
    /// is absent the behavior is unchanged (all builtins allowed).
    fn load_allowed_builtins() -> Option<HashSet<String>> {
        let config_path = std::env::var("MIRE_CONFIG").ok()?;
        let manifest = crate::avens::load_config_file(std::path::Path::new(&config_path)).ok()?;
        let builtins = manifest.builtins?;
        if !builtins.enabled {
            return None;
        }
        if builtins.allow.is_empty() {
            return None;
        }
        Some(builtins.allow.into_iter().collect())
    }

    /// Loads the `[security]` configuration.
    ///
    /// Two sources, in priority order:
    ///   1. `MIRE_SECURITY`, JSON published by the CLI from `--security-mode`,
    ///      `--extern`, `--extern-lib`, `--allow-macro` and `--allow-unsafe`.
    ///      This is the path that lets a build orchestrator pass security
    ///      without a config file, which is the point: it removes the last
    ///      reason for the compiler to read a TOML it did not write.
    ///   2. `MIRE_CONFIG`, the manifest's `[security]` section.
    ///
    /// When neither is present, returns None (open mode, backward compatible).
    fn load_security_config() -> Option<SecurityConfig> {
        if let Ok(json) = std::env::var("MIRE_SECURITY")
            && let Ok(cfg) = serde_json::from_str::<SecurityConfig>(&json)
        {
            return Some(cfg);
        }
        if let Ok(config_path) = std::env::var("MIRE_CONFIG")
            && let Ok(manifest) = crate::avens::load_config_file(std::path::Path::new(&config_path))
        {
            return manifest.security;
        }
        None
    }

    /// Check if an extern symbol is allowed in strict mode.
    /// Supports `*` suffix patterns (e.g. `rt_*` matches `rt_panic_loc`).
    fn is_extern_allowed(&self, symbol: &str) -> bool {
        let config = match &self.security_config {
            Some(c) => c,
            None => return true,
        };
        if config.mode != SecurityMode::Strict {
            return true;
        }
        if config.externs.is_empty() {
            return false;
        }
        config.externs.iter().any(|pattern| {
            if let Some(prefix) = pattern.strip_suffix('*') {
                symbol.starts_with(prefix)
            } else {
                symbol == pattern
            }
        })
    }

    /// Check if an extern lib is allowed in strict mode.
    fn is_extern_lib_allowed(&self, lib: &str) -> bool {
        let config = match &self.security_config {
            Some(c) => c,
            None => return true,
        };
        if config.mode != SecurityMode::Strict {
            return true;
        }
        if config.extern_libs.is_empty() {
            return false;
        }
        config.extern_libs.iter().any(|allowed| allowed == lib)
    }

    /// Check if a macro name is allowed in strict mode.
    ///
    /// The allowlist names a macro the way the manifest spells it, and a
    /// hierarchical name is spelled with `::` there (`assert::eq`), while the
    /// call site arrives in the dotted form the tables carry (`assert.eq`).
    /// Both sides are canonicalized before they are compared.
    fn is_macro_allowed(&self, name: &str) -> bool {
        let config = match &self.security_config {
            Some(c) => c,
            None => return true,
        };
        if config.mode != SecurityMode::Strict {
            return true;
        }
        if config.macros.is_empty() {
            return false;
        }
        macro_is_allowed(&config.macros, name)
    }

    /// Check if `unsafe` is allowed in strict mode.
    fn is_unsafe_allowed(&self) -> bool {
        match &self.security_config {
            Some(c) => c.unsafe_allowed || c.mode != SecurityMode::Strict,
            None => true,
        }
    }

    /// Check if `asm` is allowed in strict mode.
    fn is_asm_allowed(&self) -> bool {
        match &self.security_config {
            Some(c) => c.asm_allowed || c.mode != SecurityMode::Strict,
            None => true,
        }
    }

    fn collect_load_local_modules(&mut self, statements: &[Statement]) {
        for statement in statements {
            match statement {
                Statement::LoadLocal { rel_path, .. } if let Some(prefix) = rel_path.last() => {
                    self.load_local_modules.insert(prefix.clone());
                }
                Statement::Function {
                    name, attributes, ..
                } if attributes.iter().any(|a| a.name == "macro!") => {
                    // The declaration may use the hierarchical separator
                    // (`pub fn assert::eq`), while a call site arrives dotted
                    // (`assert::eq!(...)`).
                    self.macro_names.insert(crate::canonical_fn_name(name));
                }
                _ => {}
            }
        }
    }

    /// Remember which file a function was declared in.
    ///
    /// The file of the callee is what tells a call into an imported module
    /// apart from a call a module makes into itself.
    pub(super) fn record_function_origin(&mut self, key: &str, index: usize) {
        if let Some(origin) = self.statement_origins.get(index) {
            self.function_origins
                .insert(key.to_string(), origin.clone());
        }
    }

    /// Whether a call names a function of the file the call is written in.
    ///
    /// A module that calls a group of its own writes the group's name, and
    /// the loader gives that call the module's namespace — the same
    /// namespace a call from outside the module would use. The file the
    /// callee was declared in is what tells the two apart.
    pub(super) fn call_stays_inside_its_file(&self, name: &str) -> bool {
        let Some(current) = self.current_filename.as_ref() else {
            return false;
        };
        self.function_origins
            .get(&canonical_fn_name(name))
            .is_some_and(|origin| origin == current)
    }

    fn collect_global_bindings(&mut self, statements: &[Statement], statement_mask: &[bool]) {
        for (statement, checked) in statements.iter().zip(statement_mask.iter()) {
            if *checked {
                continue;
            }
            if let Statement::Let {
                name,
                data_type,
                value,
                is_mutable,
                is_constant,
                ..
            } = statement
            {
                if *is_constant {
                    self.insert_constant(name.clone());
                }
                self.insert_var(name.clone(), data_type.clone(), *is_mutable);
                self.refresh_binding_metadata(name, data_type, value.as_ref());
            }
        }
    }

    fn check_top_level_statements(&mut self, statements: &mut [Statement]) -> Result<()> {
        for (index, statement) in statements.iter_mut().enumerate() {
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
        statements: &mut [Statement],
        statement_mask: &[bool],
    ) -> Result<()> {
        if statement_mask.len() != statements.len() {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Typecheck mask length mismatch: expected {}, got {}",
                    statements.len(),
                    statement_mask.len()
                ),
            ));
        }

        for (index, (statement, should_check)) in statements
            .iter_mut()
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

    fn check_selected_statements(
        &mut self,
        statements: &mut [Statement],
        statement_mask: &[bool],
    ) -> Result<()> {
        if statement_mask.len() != statements.len() {
            return Err(type_error_at_span(
                self.current_span,
                format!(
                    "Nested typecheck mask length mismatch: expected {}, got {}",
                    statements.len(),
                    statement_mask.len()
                ),
            ));
        }

        for (statement, should_check) in statements.iter_mut().zip(statement_mask.iter().copied()) {
            if !should_check {
                continue;
            }
            self.check_statement(statement)?;
        }

        Ok(())
    }

    fn check_container_statements(&mut self, statements: &mut [Statement]) -> Result<()> {
        if let Some(mask) = self.current_nested_statement_mask() {
            let mask = mask.to_vec();
            self.check_selected_statements(statements, &mask)
        } else {
            self.check_statements(statements)
        }
    }

    fn attach_current_context(&self, err: MireError) -> MireError {
        let err = if err.span.is_unknown() {
            err.with_span(self.current_span)
        } else {
            err
        };

        let err = if err.filename().is_none() {
            if let Some(filename) = &self.current_filename {
                err.with_filename(filename.clone())
            } else {
                err
            }
        } else {
            err
        };

        if err.source().is_none() {
            if let Some(filename) = err.filename()
                && let Some(source) = self.sources_by_filename.get(filename)
            {
                return err.with_source(source.clone());
            }
            if let Some(source) = &self.base_source {
                return err.with_source(source.clone());
            }
        }

        err
    }
    fn check_statements(&mut self, statements: &mut [Statement]) -> Result<()> {
        for statement in statements {
            self.check_statement(statement)?;
        }
        Ok(())
    }

    fn check_statement(&mut self, statement: &mut Statement) -> Result<()> {
        let span = location::statement_location(statement);
        self.current_span = span;
        let result = match statement {
            Statement::Let {
                name,
                data_type,
                value,
                is_mutable,
                is_constant,
                ..
            } => self.check_let_statement(name, data_type, value, *is_mutable, *is_constant),
            Statement::LetTuple {
                names,
                value,
                is_mutable,
                ..
            } => self.check_let_tuple_statement(names, value, *is_mutable),
            Statement::Assignment { target, value, .. } => {
                self.check_assignment_statement(target, value)
            }
            Statement::Function {
                name,
                type_params,
                type_param_bounds,
                params,
                body,
                return_type,
                ..
            } => self.check_function_statement(
                name,
                type_params,
                type_param_bounds,
                params,
                body,
                return_type,
            ),
            Statement::Return(expr) => self.check_return_statement(expr),
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => self.check_if_statement(condition, then_branch, else_branch),
            Statement::While { condition, body } => self.check_while_statement(condition, body),
            Statement::For {
                variable,
                index,
                iterable,
                body,
            } => self.check_for_statement(variable, index, iterable, body),
            Statement::Find {
                variable,
                iterable,
                body,
            } => self.check_find_statement(variable, iterable, body),
            Statement::Expression(expr) => self.check_expression(expr).map(|_| ()),
            Statement::Match {
                value,
                cases,
                default,
            } => self.check_match_statement(value, cases, default),
            Statement::Unsafe { body, .. } => {
                if !self.is_unsafe_allowed() {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0023,
                        "unsafe blocks are not allowed in strict [security] mode".to_string(),
                    ));
                }
                if self.in_macro_definition && !self.is_unsafe_allowed() {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0023,
                        "unsafe blocks are not allowed in macro bodies".to_string(),
                    ));
                }
                self.check_scoped_body(body)
            }
            Statement::Asm { instructions } => {
                if !self.is_asm_allowed() {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0024,
                        "asm blocks are not allowed in strict [security] mode".to_string(),
                    ));
                }
                if self.in_macro_definition && !self.is_asm_allowed() {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0024,
                        "asm blocks are not allowed in macro bodies".to_string(),
                    ));
                }
                self.check_asm_statement(instructions)
            }
            Statement::Drop { value } => self.check_drop_statement(value),
            Statement::New {
                value,
                declared_type,
            } => self.check_new_statement(value, declared_type),
            Statement::Own { value, inner_type } => self.check_own_statement(value, inner_type),
            Statement::Move { target, value } => self.check_move_statement(target, value),
            Statement::Query {
                ops,
                bindings,
                group_by: _,
                joins: _,
                table: _,
            } => self.check_query_statement(ops, bindings),
            Statement::Impl {
                trait_name,
                type_name,
                type_params,
                methods,
                ..
            } => self.check_impl_statement(trait_name, type_name, type_params, methods),
            Statement::Type {
                name,
                parent,
                fields,
                ..
            } => self.check_type_statement(name, parent.as_deref(), fields),
            Statement::Skill {
                name,
                parent,
                methods,
                ..
            } => self.check_skill_statement(name, parent.as_deref(), methods),
            Statement::Break | Statement::Continue => Ok(()),
            Statement::ExternLib { name, .. } => {
                if !self.is_extern_lib_allowed(name) {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0022,
                        format!("extern lib '{name}' is not allowed in [security].extern_libs"),
                    ));
                }
                Ok(())
            }
            Statement::ExternFunction {
                name,
                lib_name,
                params,
                return_type,
                ..
            } => {
                self.extern_fn_names.insert(canonical_fn_name(name));
                if !self.is_extern_allowed(name) {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0022,
                        format!("extern function '{name}' is not allowed in [security].externs"),
                    ));
                }
                if !self.is_extern_lib_allowed(lib_name) {
                    return Err(type_error_code_at_span(
                        self.current_span,
                        DiagnosticCode::E0022,
                        format!("extern lib '{lib_name}' is not allowed in [security].extern_libs"),
                    ));
                }
                // The types of a function of C have a shape in C: a number,
                // a pointer, or a struct of numbers.
                let param_types: Vec<DataType> =
                    params.iter().map(|(_, data_type)| data_type.clone()).collect();
                self.check_extern_signature(name, &param_types, return_type)?;
                Ok(())
            }
            Statement::Enum { .. } | Statement::Module { .. } => Ok(()),
            Statement::Load { .. } => Ok(()),
            Statement::LoadLocal { .. } => Ok(()),
        };
        result.map_err(|err| self.attach_current_context(err))
    }
}

fn type_error(line: usize, column: usize, message: String) -> MireError {
    crate::error::type_error(line, column, message)
}

/// Whether an allowlist of macro names covers a macro.
///
/// The allowlist is written the way a manifest spells a macro, and a
/// hierarchical name is spelled with `::` there (`assert::eq`), while the
/// call site arrives in the dotted form the tables carry (`assert.eq`). Both
/// sides are canonicalized before they are compared.
fn macro_is_allowed(allowlist: &[String], name: &str) -> bool {
    let wanted = canonical_fn_name(name);
    allowlist
        .iter()
        .any(|allowed| canonical_fn_name(allowed) == wanted)
}

#[cfg(test)]
mod macro_allowlist_tests {
    use super::macro_is_allowed;

    #[test]
    fn a_hierarchical_macro_is_allowed_by_its_manifest_spelling() {
        let allowlist = vec!["assert".to_string(), "assert::eq".to_string()];
        assert!(macro_is_allowed(&allowlist, "assert.eq"));
        assert!(macro_is_allowed(&allowlist, "assert"));
    }

    #[test]
    fn a_macro_outside_the_allowlist_is_not_allowed() {
        let allowlist = vec!["assert::eq".to_string()];
        assert!(!macro_is_allowed(&allowlist, "assert.ne"));
        assert!(!macro_is_allowed(&allowlist, "dbg"));
    }
}
