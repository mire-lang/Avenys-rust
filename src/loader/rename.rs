use super::*;
use crate::canonical_fn_name;

pub(crate) fn prefix_loaded_statements_scoped(
    statements: Vec<ExpandedStatement>,
    module_name: &str,
    module_path: &Path,
    self_aliases: &HashMap<String, String>,
) -> Vec<ExpandedStatement> {
    let mut symbols_by_prefix: HashMap<String, HashSet<String>> = HashMap::new();
    for statement in &statements {
        let prefix = statement_prefix(module_name, module_path, &statement.origin);
        if let Some(name) = statement_prefixable_name(&statement.statement) {
            symbols_by_prefix
                .entry(prefix)
                .or_default()
                .insert(name.to_string());
        }
    }

    let no_aliases: HashMap<String, String> = HashMap::new();
    statements
        .into_iter()
        .map(|mut statement| {
            let prefix = statement_prefix(module_name, module_path, &statement.origin);
            if prefix.is_empty() {
                return statement;
            }
            let module_symbols = symbols_by_prefix.get(&prefix).cloned().unwrap_or_default();
            // The alias map belongs to the module this file is: it maps the
            // spellings the module's own source used to the prefix the
            // module was assigned. Statements from nested modules were
            // rewritten when those modules were expanded, so applying this
            // file's map to them would be wrong.
            let aliases = if statement.origin == module_path {
                self_aliases
            } else {
                &no_aliases
            };
            let renamer = ModuleRenamer {
                prefix: &prefix,
                module_symbols: &module_symbols,
                aliases,
                deeper_aliases: false,
            };
            statement.statement = renamer.rename_statement(statement.statement, true);
            statement
        })
        .collect()
}

/// The name a top-level declaration contributes to its module's symbol set.
///
/// Exported (`pub`) declarations get the module prefix so consumers can reach
/// them. Private declarations must be prefixed too: a private helper is
/// module-scoped, and two modules that both define `name_offset` or `close`
/// would otherwise collapse into a single symbol at link time. Whichever
/// module happened to be loaded first would silently supply the body for
/// both, which is exactly the kind of bug that depends on load order.
fn statement_prefixable_name(statement: &Statement) -> Option<&str> {
    if let Statement::ExternFunction { lib_name, .. } = statement
        && lib_name == "c"
    {
        // A C extern keeps its symbol name and the renamer never prefixes its
        // declaration, so it must not enter the set that prefixes calls.
        return None;
    }
    if let Some(name) = statement_export_name(statement) {
        return Some(name);
    }
    match statement {
        // The entry point is looked up by its bare name.
        Statement::Function { name, .. } if name != "main" => Some(name.as_str()),
        _ => None,
    }
}

fn statement_prefix(module_name: &str, module_path: &Path, origin: &Path) -> String {
    if origin == module_path {
        // A module whose name starts with an underscore is a private helper:
        // the modules that load it use its symbols without a namespace. The
        // same is true of a file whose name starts with an underscore, and
        // both spellings mean the same thing: the helper is called by the
        // names it declares, not through a prefix.
        if module_name.starts_with('_') {
            return String::new();
        }
        let file_stem = module_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if file_stem.starts_with('_') {
            return String::new();
        }
        return module_name.to_string();
    }

    let base = module_path.parent().unwrap_or(module_path);
    let Ok(relative) = origin.strip_prefix(base) else {
        return String::new();
    };

    let mut parts = Vec::new();
    for component in relative.components() {
        let part = component.as_os_str().to_string_lossy().to_string();
        if !part.is_empty() {
            parts.push(part);
        }
    }

    if parts.is_empty() {
        return module_name.to_string();
    }

    let file_name = parts.pop().unwrap();
    let file_stem = Path::new(&file_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(&file_name)
        .to_string();

    if file_stem.starts_with('_') {
        return String::new();
    }

    if file_stem == "mod" {
        if !parts.is_empty() && (parts[0] == "core" || parts[0] == "ext") {
            parts.remove(0);
        }
        if parts.is_empty() {
            module_name.to_string()
        } else {
            parts.join(".")
        }
    } else {
        if !parts.is_empty() && (parts[0] == "core" || parts[0] == "ext") {
            parts.remove(0);
        }
        parts.push(file_stem);
        if parts.is_empty() {
            module_name.to_string()
        } else {
            parts.join(".")
        }
    }
}

pub(crate) struct ModuleRenamer<'a> {
    pub(super) prefix: &'a str,
    pub(super) module_symbols: &'a HashSet<String>,
    /// Source spelling → internal prefix, for the modules the file loaded.
    pub(super) aliases: &'a HashMap<String, String>,
    /// Whether an alias only applies to a name that goes *inside* the module
    /// the alias names.
    ///
    /// The canonical path of a module and the name of a function can be the
    /// same string: `math.sum` is the sum of the math module and also the
    /// canonical path of the `math::sum` module. A reference that stops at the
    /// module's own path names the function, and the alias must leave it
    /// alone; a reference that goes deeper names something the module holds.
    pub(super) deeper_aliases: bool,
}

impl<'a> ModuleRenamer<'a> {
    pub(crate) fn rename_statement(&self, statement: Statement, top_level: bool) -> Statement {
        let mut scope_stack = vec![HashSet::new()];
        self.rename_statement_with_scope(statement, &mut scope_stack, top_level)
    }

    #[allow(clippy::ptr_arg)]
    fn rename_statement_with_scope(
        &self,
        statement: Statement,
        scope_stack: &mut Vec<HashSet<String>>,
        top_level: bool,
    ) -> Statement {
        match statement {
            Statement::Let {
                name,
                data_type,
                value,
                is_constant,
                is_mutable,
                is_static,
                visibility,
                name_line,
                name_column,
            } => {
                let name = self.rename_decl_name(name, scope_stack, top_level);
                let data_type = self.rename_data_type(data_type, scope_stack);
                let value = value.map(|expr| self.rename_expression(expr, scope_stack));
                Statement::Let {
                    name,
                    data_type,
                    value,
                    is_constant,
                    is_mutable,
                    is_static,
                    visibility,
                    name_line,
                    name_column,
                }
            }
            Statement::LetTuple {
                names,
                value,
                is_mutable,
                line,
                column,
            } => {
                let names = names
                    .into_iter()
                    .map(|name| self.rename_decl_name(name, scope_stack, top_level))
                    .collect();
                Statement::LetTuple {
                    names,
                    value: self.rename_expression(value, scope_stack),
                    is_mutable,
                    line,
                    column,
                }
            }
            Statement::Assignment {
                target,
                value,
                is_mutable,
                ..
            } => Statement::Assignment {
                target: self.rename_assignment_target(target, scope_stack),
                value: self.rename_expression(value, scope_stack),
                is_mutable,
                line: 0,
                column: 0,
            },
            Statement::Function {
                name,
                type_params,
                type_param_bounds,
                params,
                body,
                return_type,
                visibility,
                is_method,
                is_override,
                attributes,
                name_line,
                name_column,
            } => {
                let name = self.rename_decl_name(name, scope_stack, top_level);
                let mut body_scope = scope_stack.clone();
                if let Some(scope) = body_scope.last_mut() {
                    scope.extend(type_params.iter().cloned());
                    scope.extend(params.iter().map(|(name, _)| name.clone()));
                }
                let params = params
                    .into_iter()
                    .map(|(param_name, param_type)| {
                        (param_name, self.rename_data_type(param_type, scope_stack))
                    })
                    .collect();
                let type_param_bounds = type_param_bounds
                    .into_iter()
                    .map(|(bound, traits)| {
                        (
                            bound,
                            traits
                                .into_iter()
                                .map(|trait_name| self.rename_type_name(trait_name, scope_stack))
                                .collect(),
                        )
                    })
                    .collect();
                let return_type = self.rename_data_type(return_type, scope_stack);
                let body = self.rename_statement_block(body, &mut body_scope);
                Statement::Function {
                    attributes,
                    name,
                    type_params,
                    type_param_bounds,
                    params,
                    body,
                    return_type,
                    visibility,
                    is_method,
                    is_override,
                    name_line,
                    name_column,
                }
            }
            Statement::Return(expr) => {
                Statement::Return(expr.map(|expr| self.rename_expression(expr, scope_stack)))
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => Statement::If {
                condition: self.rename_expression(condition, scope_stack),
                then_branch: self.rename_statement_block(then_branch, &mut scope_stack.clone()),
                else_branch: else_branch
                    .map(|branch| self.rename_statement_block(branch, &mut scope_stack.clone())),
            },
            Statement::While { condition, body } => Statement::While {
                condition: self.rename_expression(condition, scope_stack),
                body: self.rename_statement_block(body, &mut scope_stack.clone()),
            },
            Statement::For {
                variable,
                index,
                iterable,
                body,
            } => {
                let mut body_scope = scope_stack.clone();
                if let Some(scope) = body_scope.last_mut() {
                    scope.insert(variable.clone());
                    if let Some(index) = &index {
                        scope.insert(index.clone());
                    }
                }
                Statement::For {
                    variable,
                    index,
                    iterable: self.rename_expression(iterable, scope_stack),
                    body: self.rename_statement_block(body, &mut body_scope),
                }
            }
            Statement::Expression(expr) => {
                Statement::Expression(self.rename_expression(expr, scope_stack))
            }
            Statement::Break => Statement::Break,
            Statement::Continue => Statement::Continue,
            Statement::Find {
                variable,
                iterable,
                body,
            } => {
                let mut body_scope = scope_stack.clone();
                if let Some(scope) = body_scope.last_mut() {
                    scope.insert(variable.clone());
                }
                Statement::Find {
                    variable,
                    iterable: self.rename_expression(iterable, scope_stack),
                    body: self.rename_statement_block(body, &mut body_scope),
                }
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                let value = self.rename_expression(value, scope_stack);
                let cases = cases
                    .into_iter()
                    .map(|(pattern, body)| {
                        let pattern = self.rename_match_pattern(pattern, scope_stack);
                        let mut case_scope = scope_stack.clone();
                        if let Some(scope) = case_scope.last_mut() {
                            scope.extend(match_pattern_bindings(&pattern));
                        }
                        (pattern, self.rename_statement_block(body, &mut case_scope))
                    })
                    .collect();
                let default = self.rename_statement_block(default, &mut scope_stack.clone());
                Statement::Match {
                    value,
                    cases,
                    default,
                }
            }
            Statement::Type {
                visibility,
                name,
                type_params,
                type_param_bounds,
                parent,
                fields,
                attributes,
                ..
            } => {
                let name = self.rename_decl_name(name, scope_stack, top_level);
                let mut fields_scope = scope_stack.clone();
                if let Some(scope) = fields_scope.last_mut() {
                    scope.extend(type_params.iter().cloned());
                }
                let type_param_bounds = type_param_bounds
                    .into_iter()
                    .map(|(bound, traits)| {
                        (
                            bound,
                            traits
                                .into_iter()
                                .map(|trait_name| self.rename_type_name(trait_name, scope_stack))
                                .collect(),
                        )
                    })
                    .collect();
                let parent = parent.map(|parent| self.rename_type_name(parent, scope_stack));
                let fields = self.rename_statement_block(fields, &mut fields_scope);
                Statement::Type {
                    visibility,
                    name,
                    type_params,
                    type_param_bounds,
                    parent,
                    fields,
                    attributes,
                    line: 0,
                    column: 0,
                    end_line: 0,
                    end_column: 0,
                }
            }
            Statement::Skill {
                name,
                visibility,
                parent,
                type_params,
                methods,
            } => Statement::Skill {
                name: self.rename_decl_name(name, scope_stack, top_level),
                visibility,
                parent,
                type_params,
                methods: methods
                    .into_iter()
                    .map(|mut method| {
                        method.params = method
                            .params
                            .into_iter()
                            .map(|(param_name, param_type)| {
                                (param_name, self.rename_data_type(param_type, scope_stack))
                            })
                            .collect();
                        method.return_type = self.rename_data_type(method.return_type, scope_stack);
                        method
                    })
                    .collect(),
            },
            Statement::Impl {
                trait_name,
                type_name,
                type_params,
                type_param_bounds,
                methods,
            } => {
                let mut body_scope = scope_stack.clone();
                if let Some(scope) = body_scope.last_mut() {
                    scope.extend(type_params.iter().cloned());
                }
                let trait_name = trait_name.map(|name| self.rename_type_name(name, scope_stack));
                let type_name = self.rename_type_name(type_name, scope_stack);
                let type_param_bounds = type_param_bounds
                    .into_iter()
                    .map(|(bound, traits)| {
                        (
                            bound,
                            traits
                                .into_iter()
                                .map(|trait_name| self.rename_type_name(trait_name, scope_stack))
                                .collect(),
                        )
                    })
                    .collect();
                let methods = self.rename_statement_block(methods, &mut body_scope);
                Statement::Impl {
                    trait_name,
                    type_name,
                    type_params,
                    type_param_bounds,
                    methods,
                }
            }
            Statement::ExternLib {
                name,
                path,
                line,
                column,
            } => Statement::ExternLib {
                name: self.rename_decl_name(name, scope_stack, top_level),
                path,
                line,
                column,
            },
            Statement::ExternFunction {
                name,
                lib_name,
                params,
                return_type,
                visibility,
                line,
                column,
            } => Statement::ExternFunction {
                name: self.rename_extern_name(name, scope_stack, top_level, &lib_name),
                lib_name,
                params: params
                    .into_iter()
                    .map(|(param_name, param_type)| {
                        (param_name, self.rename_data_type(param_type, scope_stack))
                    })
                    .collect(),
                return_type: self.rename_data_type(return_type, scope_stack),
                visibility,
                line,
                column,
            },
            Statement::Unsafe {
                line, column, body, ..
            } => Statement::Unsafe {
                line,
                column,
                body: self.rename_statement_block(body, &mut scope_stack.clone()),
            },
            Statement::Asm { instructions } => Statement::Asm {
                instructions: instructions
                    .into_iter()
                    .map(|(name, expr)| (name, self.rename_expression(expr, scope_stack)))
                    .collect(),
            },
            Statement::Load {
                path,
                alias,
                items,
                line,
                column,
            } => Statement::Load {
                path,
                alias,
                items,
                line,
                column,
            },
            Statement::LoadLocal { .. } => statement,
            Statement::Module { name } => Statement::Module {
                name: self.rename_decl_name(name, scope_stack, top_level),
            },
            Statement::Drop { value } => Statement::Drop {
                value: self.rename_expression(value, scope_stack),
            },
            Statement::New {
                value,
                declared_type,
            } => Statement::New {
                value: value.map(|expr| self.rename_expression(expr, scope_stack)),
                declared_type: self.rename_data_type(declared_type, scope_stack),
            },
            Statement::Own { value, inner_type } => Statement::Own {
                value: value.map(|expr| self.rename_expression(expr, scope_stack)),
                inner_type: self.rename_data_type(inner_type, scope_stack),
            },
            Statement::Move { target, value } => Statement::Move {
                target: self.rename_decl_name(target, scope_stack, top_level),
                value: self.rename_expression(value, scope_stack),
            },
            Statement::Enum {
                visibility,
                name,
                type_params,
                type_param_bounds,
                variants,
            } => {
                let name = self.rename_decl_name(name, scope_stack, top_level);
                let type_param_bounds = type_param_bounds
                    .into_iter()
                    .map(|(bound, traits)| {
                        (
                            bound,
                            traits
                                .into_iter()
                                .map(|trait_name| self.rename_type_name(trait_name, scope_stack))
                                .collect(),
                        )
                    })
                    .collect();
                let variants = variants
                    .into_iter()
                    .map(|variant| self.rename_enum_variant(variant, &name, scope_stack))
                    .collect();
                Statement::Enum {
                    visibility,
                    name,
                    type_params,
                    type_param_bounds,
                    variants,
                }
            }
            Statement::Query {
                table,
                bindings,
                ops,
                joins,
                group_by,
            } => Statement::Query {
                table,
                bindings,
                ops: ops
                    .into_iter()
                    .map(|op| self.rename_query_op(op, scope_stack))
                    .collect(),
                joins,
                group_by,
            },
        }
    }

    pub(super) fn rename_statement_block(
        &self,
        statements: Vec<Statement>,
        scope_stack: &mut Vec<HashSet<String>>,
    ) -> Vec<Statement> {
        let mut renamed = Vec::with_capacity(statements.len());
        for statement in statements {
            let renamed_statement = self.rename_statement_with_scope(statement, scope_stack, false);
            let bindings = statement_bindings(&renamed_statement);
            if let Some(scope) = scope_stack.last_mut() {
                scope.extend(bindings);
            }
            renamed.push(renamed_statement);
        }
        renamed
    }

    fn rename_decl_name(
        &self,
        name: String,
        scope_stack: &[HashSet<String>],
        top_level: bool,
    ) -> String {
        if top_level && self.should_prefix(&name, scope_stack) {
            format!("{}.{}", self.prefix, name)
        } else {
            name
        }
    }

    fn rename_extern_name(
        &self,
        name: String,
        scope_stack: &[HashSet<String>],
        top_level: bool,
        lib_name: &str,
    ) -> String {
        if lib_name == "c" {
            name
        } else if top_level && self.should_prefix(&name, scope_stack) {
            format!("{}.{}", self.prefix, name)
        } else {
            name
        }
    }

    pub(super) fn rename_type_name(&self, name: String, scope_stack: &[HashSet<String>]) -> String {
        let name = self.apply_alias(name, scope_stack);
        if self.should_prefix(&name, scope_stack) {
            format!("{}.{}", self.prefix, name)
        } else {
            name
        }
    }

    /// Replace the source spelling of a loaded module with the prefix that
    /// module actually carries.
    ///
    /// The longest matching spelling wins, so `mire.pal.fs.exists` is rewritten
    /// by the `mire.pal.fs` entry and not by a shorter `fs` entry that another
    /// module owns. A local binding of the same name shadows the module: a
    /// variable called `fs` is a value, not a namespace.
    ///
    /// With `deeper_aliases` set, only a spelling the name goes *inside* is
    /// used: `math.sum` names the math module's own sum, not the `math::sum`
    /// module, and `math.sum.fsum` names a function of that module.
    pub(super) fn apply_alias(&self, name: String, scope_stack: &[HashSet<String>]) -> String {
        if self.aliases.is_empty() {
            return name;
        }
        let head = name.split('.').next().unwrap_or(name.as_str());
        if is_shadowed(scope_stack, head) {
            return name;
        }

        let mut matches: Vec<(&String, &String)> = self
            .aliases
            .iter()
            .filter(|(spelling, _)| {
                if spelling.is_empty() {
                    return false;
                }
                name == **spelling
                    || (name.starts_with(spelling.as_str())
                        && name.as_bytes().get(spelling.len()) == Some(&b'.'))
            })
            .collect();
        matches.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

        let chosen = if self.deeper_aliases {
            let name_segments = name.split('.').count();
            matches
                .iter()
                .copied()
                .find(|(spelling, _)| spelling.split('.').count() < name_segments)
        } else {
            matches.first().copied()
        };

        let Some((spelling, prefix)) = chosen else {
            return name;
        };
        if prefix.is_empty() {
            // A bare module name is not a value; drop the spelling only when
            // something follows it.
            if name.len() == spelling.len() {
                return name;
            }
            return name[spelling.len() + 1..].to_string();
        }
        format!("{}{}", prefix, &name[spelling.len()..])
    }

    fn should_prefix(&self, name: &str, scope_stack: &[HashSet<String>]) -> bool {
        if self.module_symbols.contains(name)
            && !is_shadowed(scope_stack, name)
            && !name.contains('.')
        {
            return true;
        }
        self.should_prefix_nested_group(name, scope_stack)
    }

    /// Whether a call to a nested group of this module needs the module prefix.
    ///
    /// The parser normalizes `group::child` to `group.child` while the
    /// declaration keeps the `::`, so the call arrives here spelled with a
    /// dot and the declaration with two colons. Both name the same symbol,
    /// and the call needs the prefix the declaration is given — otherwise a
    /// loaded module cannot call a group of its own.
    ///
    /// Only a symbol the module declares itself is eligible. A symbol whose
    /// name already carries a dot was prefixed by an inner load, and the
    /// calls that reach it are already spelled the way that prefix made
    /// them, so they are left alone.
    fn should_prefix_nested_group(&self, name: &str, scope_stack: &[HashSet<String>]) -> bool {
        if !name.contains('.') {
            return false;
        }
        // A local binding of the same name is a value, not a namespace: the
        // call is a method call on the local and not a call into the group.
        let head = name.split('.').next().unwrap_or(name);
        if is_shadowed(scope_stack, head) {
            return false;
        }
        self.module_symbols
            .iter()
            .any(|symbol| !symbol.contains('.') && canonical_fn_name(symbol) == name)
    }

    pub(super) fn rename_data_type(
        &self,
        data_type: DataType,
        scope_stack: &[HashSet<String>],
    ) -> DataType {
        match data_type {
            DataType::StructNamed(name) => {
                DataType::StructNamed(self.rename_type_name(name, scope_stack))
            }
            DataType::EnumNamed(name) => {
                DataType::EnumNamed(self.rename_type_name(name, scope_stack))
            }
            DataType::DynTrait {
                trait_name,
                type_args,
            } => DataType::DynTrait {
                trait_name: self.rename_type_name(trait_name, scope_stack),
                type_args: type_args
                    .iter()
                    .map(|arg| self.rename_data_type(arg.clone(), scope_stack))
                    .collect(),
            },
            DataType::Vector {
                element_type,
                dynamic,
            } => DataType::Vector {
                element_type: Box::new(self.rename_data_type(*element_type, scope_stack)),
                dynamic,
            },
            DataType::Slice { element_type } => DataType::Slice {
                element_type: Box::new(self.rename_data_type(*element_type, scope_stack)),
            },
            DataType::Result { ok, err } => DataType::Result {
                ok: Box::new(self.rename_data_type(*ok, scope_stack)),
                err: Box::new(self.rename_data_type(*err, scope_stack)),
            },
            DataType::Maybe { inner } => DataType::Maybe {
                inner: Box::new(self.rename_data_type(*inner, scope_stack)),
            },
            DataType::Box { inner } => DataType::Box {
                inner: Box::new(self.rename_data_type(*inner, scope_stack)),
            },
            DataType::Map {
                key_type,
                value_type,
            } => DataType::Map {
                key_type: Box::new(self.rename_data_type(*key_type, scope_stack)),
                value_type: Box::new(self.rename_data_type(*value_type, scope_stack)),
            },
            DataType::Array { element_type, size } => DataType::Array {
                element_type: Box::new(self.rename_data_type(*element_type, scope_stack)),
                size,
            },
            DataType::Ref { inner } => DataType::Ref {
                inner: Box::new(self.rename_data_type(*inner, scope_stack)),
            },
            DataType::RefMut { inner } => DataType::RefMut {
                inner: Box::new(self.rename_data_type(*inner, scope_stack)),
            },
            other => other,
        }
    }

    fn rename_assignment_target(
        &self,
        target: AssignmentTarget,
        scope_stack: &[HashSet<String>],
    ) -> AssignmentTarget {
        match target {
            AssignmentTarget::Variable(name) => {
                AssignmentTarget::Variable(self.rename_type_name(name, scope_stack))
            }
            AssignmentTarget::Field(path) => {
                let mut parts = path.split('.').map(ToString::to_string).collect::<Vec<_>>();
                if let Some(root) = parts.first_mut() {
                    *root = self.rename_type_name(root.clone(), scope_stack);
                }
                AssignmentTarget::Field(parts.join("."))
            }
            AssignmentTarget::Index { target, index } => AssignmentTarget::Index {
                target: Box::new(self.rename_expression(*target, scope_stack)),
                index: Box::new(self.rename_expression(*index, scope_stack)),
            },
            AssignmentTarget::Dereference { target } => AssignmentTarget::Dereference {
                target: Box::new(self.rename_expression(*target, scope_stack)),
            },
        }
    }

    pub(super) fn rename_match_pattern(
        &self,
        pattern: Expression,
        scope_stack: &[HashSet<String>],
    ) -> Expression {
        match pattern {
            Expression::EnumVariant {
                enum_name,
                variant_name,
                payloads,
                data_type,
                ..
            } => Expression::EnumVariant {
                enum_name: self.rename_type_name(enum_name, scope_stack),
                variant_name,
                payloads: payloads
                    .into_iter()
                    .map(|payload| match payload {
                        Expression::Identifier(_) => payload,
                        other => self.rename_expression(other, scope_stack),
                    })
                    .collect(),
                data_type,
                line: 0,
                column: 0,
            },
            Expression::EnumVariantPath {
                enum_name,
                variant_name,
                data_type,
                ..
            } => Expression::EnumVariantPath {
                enum_name: self.rename_type_name(enum_name, scope_stack),
                variant_name,
                data_type,
                line: 0,
                column: 0,
            },
            Expression::Call {
                name,
                args,
                type_args,
                name_line,
                name_column,
                data_type,
            } if name == "__match_guard" || name == "__match_or" => Expression::Call {
                name,
                args: args
                    .into_iter()
                    .map(|arg| self.rename_match_pattern(arg, scope_stack))
                    .collect(),
                type_args: type_args
                    .into_iter()
                    .map(|data_type| self.rename_data_type(data_type, scope_stack))
                    .collect(),
                name_line,
                name_column,
                data_type,
            },
            other => self.rename_expression(other, scope_stack),
        }
    }
}

fn is_shadowed(scope_stack: &[HashSet<String>], name: &str) -> bool {
    scope_stack.iter().rev().any(|scope| scope.contains(name))
}

pub(super) fn match_pattern_bindings(pattern: &Expression) -> Vec<String> {
    let mut bindings = Vec::new();
    match pattern {
        Expression::EnumVariant { payloads, .. } => {
            for payload in payloads {
                if let Expression::Identifier(Identifier { name, .. }) = payload {
                    bindings.push(name.clone());
                }
            }
        }
        Expression::Call { name, args, .. } if name == "__match_guard" || name == "__match_or" => {
            if let Some(inner) = args.first() {
                bindings.extend(match_pattern_bindings(inner));
            }
        }
        _ => {}
    }
    bindings
}

fn statement_bindings(statement: &Statement) -> Vec<String> {
    let mut bindings = Vec::new();
    match statement {
        Statement::Let { name, .. }
        | Statement::Function { name, .. }
        | Statement::Type { name, .. }
        | Statement::Skill { name, .. }
        | Statement::Module { name, .. }
        | Statement::Enum { name, .. }
        | Statement::ExternLib { name, .. }
        | Statement::ExternFunction { name, .. } => bindings.push(name.clone()),
        Statement::For {
            variable, index, ..
        } => {
            bindings.push(variable.clone());
            if let Some(index) = index {
                bindings.push(index.clone());
            }
        }
        Statement::Find { variable, .. }
        | Statement::Move {
            target: variable, ..
        } => bindings.push(variable.clone()),
        _ => {}
    }
    bindings
}

/// Rewrite the canonical paths a program wrote to the prefixes the modules
/// were assigned.
///
/// A program names a module by the path it knows: `crypto::encode::base64`
/// is the canonical path of Kioto's base64 module. The module may carry a
/// shorter prefix when another module claimed the short name first, and the
/// spelling in the program has to follow it.
///
/// The rewrite matters because name lookup strips leading namespaces to find
/// a symbol, and two modules can answer to the same stripped name. With the
/// platform layer's `encode` category and Kioto's `crypto::encode` in one
/// program, `encode.base64.decode` is the platform layer's decoder while
/// `crypto.encode.base64.decode` is Kioto's. Rewriting the canonical path to
/// the assigned prefix settles it, because the program said which module it
/// meant.
///
/// Only the program's own file is rewritten. The statements of a loaded module
/// already carry the prefix the loader gave them, and a name the loader wrote
/// is the name of a symbol: `math.sum` is the sum of the math module, not the
/// canonical path of the `math::sum` module, and rewriting it would send the
/// call to the wrong body.
pub(crate) fn apply_namespace_aliases(
    statements: Vec<ExpandedStatement>,
    aliases: &HashMap<String, String>,
    program_file: &Path,
) -> Vec<ExpandedStatement> {
    if aliases.is_empty() {
        return statements;
    }
    let no_symbols: HashSet<String> = HashSet::new();
    statements
        .into_iter()
        .map(|mut statement| {
            if statement.origin != program_file {
                return statement;
            }
            let renamer = ModuleRenamer {
                prefix: "",
                module_symbols: &no_symbols,
                aliases,
                deeper_aliases: true,
            };
            statement.statement = renamer.rename_statement(statement.statement, true);
            statement
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::{DataType, Expression, Identifier, Visibility};
    use std::path::PathBuf;

    fn function(name: &str, body: Vec<Statement>) -> Statement {
        Statement::Function {
            name: name.to_string(),
            attributes: vec![],
            type_params: vec![],
            type_param_bounds: vec![],
            params: vec![],
            body,
            return_type: DataType::None,
            visibility: Visibility::Public,
            is_method: false,
            is_override: false,
            name_line: 0,
            name_column: 0,
        }
    }

    fn private_function(name: &str, body: Vec<Statement>) -> Statement {
        Statement::Function {
            name: name.to_string(),
            attributes: vec![],
            type_params: vec![],
            type_param_bounds: vec![],
            params: vec![],
            body,
            return_type: DataType::None,
            visibility: Visibility::Private,
            is_method: false,
            is_override: false,
            name_line: 0,
            name_column: 0,
        }
    }

    fn call(name: &str) -> Expression {
        Expression::Call {
            name: name.to_string(),
            args: vec![],
            type_args: vec![],
            name_line: 0,
            name_column: 0,
            data_type: DataType::Unknown,
        }
    }

    /// A local binding of a name, with a value of the same name.
    fn local(name: &str, value: &str) -> Statement {
        Statement::Let {
            name: name.to_string(),
            data_type: DataType::Unknown,
            value: Some(Expression::Identifier(Identifier {
                name: value.to_string(),
                data_type: DataType::Unknown,
                line: 0,
                column: 0,
            })),
            is_constant: false,
            is_mutable: false,
            is_static: false,
            visibility: Visibility::Private,
            name_line: 0,
            name_column: 0,
        }
    }

    fn statement_name(statement: &Statement) -> String {
        match statement {
            Statement::Function { name, .. } => name.clone(),
            other => panic!("expected a function, got {other:?}"),
        }
    }

    fn called_name(statement: &Statement) -> String {
        match statement {
            Statement::Function { body, .. } => match body.as_slice() {
                [Statement::Return(Some(Expression::Call { name, .. }))] => name.clone(),
                _ => panic!("expected a function returning a call, got {statement:?}"),
            },
            other => panic!("expected a function, got {other:?}"),
        }
    }

    fn prefix(
        statements: Vec<ExpandedStatement>,
        module: &str,
        path: &Path,
    ) -> Vec<ExpandedStatement> {
        prefix_loaded_statements_scoped(statements, module, path, &HashMap::new())
    }

    /// A loaded module calls a group of its own.
    ///
    /// The parser normalizes `group::child` to `group.child` while the
    /// declaration keeps the `::`, so the call has to be given the module
    /// prefix the declaration is given. Without that the call reaches the
    /// backend as `group.child` while the function lives at
    /// `module.group.child`, and the call does not resolve.
    #[test]
    fn a_loaded_module_calls_a_group_of_its_own() {
        let origin = PathBuf::from("/pkg/src/math.mire");
        let statements = vec![
            ExpandedStatement {
                statement: function("list::total", vec![Statement::Return(None)]),
                origin: origin.clone(),
            },
            ExpandedStatement {
                statement: function("mean", vec![Statement::Return(Some(call("list.total")))]),
                origin,
            },
        ];

        let prefixed = prefix(statements, "math", &PathBuf::from("/pkg/src/math.mire"));

        assert_eq!(statement_name(&prefixed[0].statement), "math.list::total");
        assert_eq!(called_name(&prefixed[1].statement), "math.list.total");
    }

    /// A name that already carries a prefix was prefixed by an inner load and
    /// must not be prefixed a second time.
    #[test]
    fn an_already_prefixed_name_is_not_prefixed_again() {
        let origin = PathBuf::from("/pkg/src/math.mire");
        let statements = vec![ExpandedStatement {
            statement: function(
                "mean",
                vec![Statement::Return(Some(call("math.list.total")))],
            ),
            origin,
        }];

        let prefixed = prefix(statements, "math", &PathBuf::from("/pkg/src/math.mire"));

        assert_eq!(called_name(&prefixed[0].statement), "math.list.total");
    }

    /// A call into a module the file loaded is not a call into a group of
    /// this module, and keeps the name the loaded module gave it.
    #[test]
    fn a_call_into_a_loaded_module_keeps_its_name() {
        let origin = PathBuf::from("/pkg/src/math.mire");
        let statements = vec![ExpandedStatement {
            statement: function("total", vec![Statement::Return(Some(call("vec.get.i64")))]),
            origin,
        }];

        let prefixed = prefix(statements, "math", &PathBuf::from("/pkg/src/math.mire"));

        assert_eq!(called_name(&prefixed[0].statement), "vec.get.i64");
    }

    /// A local binding of the same name is a value, not a namespace.
    #[test]
    fn a_local_binding_shadows_a_group_name() {
        let origin = PathBuf::from("/pkg/src/math.mire");
        let statements = vec![
            ExpandedStatement {
                statement: function("list::total", vec![Statement::Return(None)]),
                origin: origin.clone(),
            },
            ExpandedStatement {
                statement: function(
                    "mean",
                    vec![
                        local("list", "list"),
                        Statement::Return(Some(Expression::Identifier(Identifier {
                            name: "list.total".to_string(),
                            data_type: DataType::Unknown,
                            line: 0,
                            column: 0,
                        }))),
                    ],
                ),
                origin,
            },
        ];

        let prefixed = prefix(statements, "math", &PathBuf::from("/pkg/src/math.mire"));

        // The module declares the group `list::total`, so the name would be
        // prefixed without the local binding (the next test says so). The
        // binding is what keeps the name as it is: the call is a method call
        // on the local and not a call into the group.
        match &prefixed[1].statement {
            Statement::Function { body, .. } => match body.as_slice() {
                [
                    Statement::Let { .. },
                    Statement::Return(Some(Expression::Identifier(identifier))),
                ] => {
                    assert_eq!(identifier.name, "list.total");
                }
                _ => panic!("expected an identifier, got {:?}", prefixed[1].statement),
            },
            other => panic!("expected a function, got {other:?}"),
        }
    }

    /// The same name without the local binding is a call into the group.
    ///
    /// This is the other half of the test above: the name is only left alone
    /// because of the binding, and not because the group is unknown.
    #[test]
    fn a_call_into_a_group_of_the_module_is_prefixed() {
        let origin = PathBuf::from("/pkg/src/math.mire");
        let statements = vec![
            ExpandedStatement {
                statement: function("list::total", vec![Statement::Return(None)]),
                origin: origin.clone(),
            },
            ExpandedStatement {
                statement: function(
                    "mean",
                    vec![Statement::Return(Some(Expression::Identifier(Identifier {
                        name: "list.total".to_string(),
                        data_type: DataType::Unknown,
                        line: 0,
                        column: 0,
                    })))],
                ),
                origin,
            },
        ];

        let prefixed = prefix(statements, "math", &PathBuf::from("/pkg/src/math.mire"));

        match &prefixed[1].statement {
            Statement::Function { body, .. } => match body.as_slice() {
                [Statement::Return(Some(Expression::Identifier(identifier)))] => {
                    assert_eq!(identifier.name, "math.list.total");
                }
                _ => panic!("expected an identifier, got {:?}", prefixed[1].statement),
            },
            other => panic!("expected a function, got {other:?}"),
        }
    }

    /// Private top-level helpers are module-scoped.
    ///
    /// Two modules may legitimately both define a private `helper`. Without a
    /// prefix the two declarations collapse into one symbol, and whichever
    /// module was loaded first silently supplies the body for both — a bug
    /// that depends on load order. The declaration and every call to it must
    /// carry the module prefix.
    #[test]
    fn a_private_helper_is_scoped_to_its_module() {
        let load = |module: &str| {
            let path = PathBuf::from(format!("/pkg/src/{module}.mire"));
            let statements = vec![
                ExpandedStatement {
                    statement: private_function("helper", vec![Statement::Return(None)]),
                    origin: path.clone(),
                },
                ExpandedStatement {
                    statement: private_function(
                        "caller",
                        vec![Statement::Return(Some(call("helper")))],
                    ),
                    origin: path.clone(),
                },
            ];
            prefix(statements, module, &path)
        };

        let alpha = load("alpha");
        let beta = load("beta");

        assert_eq!(statement_name(&alpha[0].statement), "alpha.helper");
        assert_eq!(called_name(&alpha[1].statement), "alpha.helper");
        assert_eq!(statement_name(&beta[0].statement), "beta.helper");
        assert_eq!(called_name(&beta[1].statement), "beta.helper");
    }

    /// A call inside a `use!` wrapper is renamed like any other call.
    ///
    /// The wrapper names a symbol of another module, so its own name is left
    /// alone; the arguments are expressions of the current module, and a
    /// private helper among them needs the module prefix. Without it the call
    /// and the declaration carry two different names and the call does not
    /// resolve.
    #[test]
    fn a_private_helper_called_inside_a_use_macro_is_prefixed() {
        let origin = PathBuf::from("/pkg/src/registry.mire");
        let statements = vec![
            ExpandedStatement {
                statement: private_function("sc", vec![Statement::Return(None)]),
                origin: origin.clone(),
            },
            ExpandedStatement {
                statement: private_function(
                    "caller",
                    vec![Statement::Return(Some(Expression::UseMacro {
                        inner: Box::new(Expression::Call {
                            name: "util::trim_value".to_string(),
                            args: vec![call("sc")],
                            type_args: vec![],
                            name_line: 0,
                            name_column: 0,
                            data_type: DataType::Unknown,
                        }),
                    }))],
                ),
                origin,
            },
        ];

        let prefixed = prefix(
            statements,
            "registry",
            &PathBuf::from("/pkg/src/registry.mire"),
        );

        assert_eq!(statement_name(&prefixed[0].statement), "registry.sc");
        match &prefixed[1].statement {
            Statement::Function { body, .. } => match body.as_slice() {
                [Statement::Return(Some(Expression::UseMacro { inner }))] => match inner.as_ref() {
                    Expression::Call { name, args, .. } => {
                        assert_eq!(name, "util::trim_value");
                        match args.as_slice() {
                            [Expression::Call { name, .. }] => assert_eq!(name, "registry.sc"),
                            other => panic!("expected a call, got {other:?}"),
                        }
                    }
                    other => panic!("expected a call, got {other:?}"),
                },
                other => panic!("expected a use! expression, got {other:?}"),
            },
            other => panic!("expected a function, got {other:?}"),
        }
    }
}
