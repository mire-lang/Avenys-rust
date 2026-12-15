use crate::parser::ast::{DataType, Expression, Statement};
use std::collections::HashMap;

pub fn monomorphize_program(program: &mut Vec<Statement>) {
    monomorphize_generic_functions(program);
    monomorphize_generic_types(program);
}

/// Gives every generic function a copy per concrete instantiation.
///
/// The type checker resolves the type arguments of every call, so by the time
/// this runs each call names the concrete types it was checked against. The
/// copy has those types substituted, and the call is rewritten to its name.
/// A function that is never called generically keeps its declaration, which
/// is the fallback the compiler emits for a type parameter.
pub fn monomorphize_generic_functions(program: &mut Vec<Statement>) {
    let mut generic_funcs: HashMap<String, (Vec<String>, Statement)> = HashMap::new();

    for stmt in program.iter() {
        match stmt {
            Statement::Function { name, type_params, .. } if !type_params.is_empty() => {
                // A declaration keeps the `::` of its source spelling while a
                // call carries the same path with a `.` between the segments
                // (`pub fn foo::bar[T]` is called as `foo.bar(x)`), so the
                // table is keyed by the canonical name on both sides. Without
                // this the call never found its declaration, the generic one
                // was dropped as dead, and the call reached the backend with
                // no target.
                generic_funcs.insert(
                    crate::canonical_fn_name(name),
                    (type_params.clone(), stmt.clone()),
                );
            }
            _ => {}
        }
    }

    if generic_funcs.is_empty() {
        return;
    }

    // The type checker resolved the type arguments of every call, so each call
    // names the concrete types it was checked against. The copy has those
    // types substituted, and the call is rewritten to its name.
    //
    // A copy may call another generic function, so the pass repeats until it
    // reaches a fixed point: the copies of the first round are concrete enough
    // for the calls inside them to be resolved in the next one.
    let mut collector = MonoCollector {
        generic_funcs: &generic_funcs,
        mono_names: HashMap::new(),
        created: Vec::new(),
    };

    let mut rounds = 0;
    loop {
        let before = collector.created.len();
        for stmt in program.iter_mut() {
            collector.walk_statement(stmt);
        }
        let mut index = before;
        while index < collector.created.len() {
            let mut stmt = collector.created[index].clone();
            collector.walk_statement(&mut stmt);
            collector.created[index] = stmt;
            index += 1;
        }
        if collector.created.len() == before {
            break;
        }
        rounds += 1;
        if rounds > 32 {
            break;
        }
    }

    let created = std::mem::take(&mut collector.created);
    program.extend(created);

    // A generic declaration whose calls were all rewritten is dead: its
    // parameter has no layout of its own, so the copy would compile to a
    // function whose signature does not match its callers. It is removed.
    let generic_names: Vec<String> = generic_funcs.keys().cloned().collect();
    let still_called = called_generic_names(program, &generic_names);
    program.retain(|stmt| match stmt {
        Statement::Function { name, type_params, .. } if !type_params.is_empty() => {
            still_called.contains(name)
        }
        _ => true,
    });
}

/// The generic functions that still have a call somewhere in the program.
fn called_generic_names(program: &[Statement], generic_names: &[String]) -> Vec<String> {
    let mut called = Vec::new();
    for stmt in program {
        let mut names = Vec::new();
        collect_called_names(stmt, &mut names);
        for name in names {
            if generic_names.contains(&name) && !called.contains(&name) {
                called.push(name);
            }
        }
    }
    called
}

fn collect_called_names(stmt: &Statement, names: &mut Vec<String>) {
    match stmt {
        Statement::Function { body, .. } => {
            for s in body {
                collect_called_names(s, names);
            }
        }
        Statement::Impl { methods, .. } => {
            for m in methods {
                collect_called_names(m, names);
            }
        }
        Statement::Let { value, .. } => {
            if let Some(expr) = value {
                collect_called_names_expr(expr, names);
            }
        }
        Statement::LetTuple { value, .. } | Statement::Assignment { value, .. } => {
            collect_called_names_expr(value, names);
        }
        Statement::Return(Some(expr)) | Statement::Expression(expr) => {
            collect_called_names_expr(expr, names);
        }
        Statement::Drop { value } | Statement::Move { value, .. } => {
            collect_called_names_expr(value, names);
        }
        Statement::New { value, .. } | Statement::Own { value, .. } => {
            if let Some(expr) = value {
                collect_called_names_expr(expr, names);
            }
        }
        Statement::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_called_names_expr(condition, names);
            for s in then_branch {
                collect_called_names(s, names);
            }
            if let Some(branch) = else_branch {
                for s in branch {
                    collect_called_names(s, names);
                }
            }
        }
        Statement::While { condition, body } => {
            collect_called_names_expr(condition, names);
            for s in body {
                collect_called_names(s, names);
            }
        }
        Statement::For { iterable, body, .. } | Statement::Find { iterable, body, .. } => {
            collect_called_names_expr(iterable, names);
            for s in body {
                collect_called_names(s, names);
            }
        }
        Statement::Match {
            value,
            cases,
            default,
        } => {
            collect_called_names_expr(value, names);
            for (_, case_body) in cases {
                for s in case_body {
                    collect_called_names(s, names);
                }
            }
            for s in default {
                collect_called_names(s, names);
            }
        }
        Statement::Unsafe { body, .. } => {
            for s in body {
                collect_called_names(s, names);
            }
        }
        _ => {}
    }
}

fn collect_called_names_expr(expr: &Expression, names: &mut Vec<String>) {
    match expr {
        Expression::Call { name, args, .. } => {
            names.push(name.clone());
            for arg in args {
                collect_called_names_expr(arg, names);
            }
        }
        Expression::BinaryOp { left, right, .. } => {
            collect_called_names_expr(left, names);
            collect_called_names_expr(right, names);
        }
        Expression::UnaryOp { operand, .. } => collect_called_names_expr(operand, names),
        Expression::NamedArg { value, .. } => collect_called_names_expr(value, names),
        Expression::List { elements, .. } | Expression::Tuple { elements, .. } => {
            for element in elements {
                collect_called_names_expr(element, names);
            }
        }
        Expression::Dict { entries, .. } => {
            for (key, value) in entries {
                collect_called_names_expr(key, names);
                collect_called_names_expr(value, names);
            }
        }
        Expression::Index { target, index, .. } => {
            collect_called_names_expr(target, names);
            collect_called_names_expr(index, names);
        }
        Expression::MemberAccess { target, .. } => collect_called_names_expr(target, names),
        Expression::Closure { body, .. } => {
            for s in body {
                collect_called_names(s, names);
            }
        }
        Expression::Reference { expr, .. } | Expression::Dereference { expr, .. } => {
            collect_called_names_expr(expr, names)
        }
        Expression::Box { value, .. } => collect_called_names_expr(value, names),
        Expression::Pipeline { input, stage, .. } => {
            collect_called_names_expr(input, names);
            collect_called_names_expr(stage, names);
        }
        Expression::Try { expr, .. } => collect_called_names_expr(expr, names),
        Expression::Ok { value, .. }
        | Expression::Err { value, .. }
        | Expression::Some { value, .. } => collect_called_names_expr(value, names),
        Expression::Match {
            value,
            cases,
            default,
            ..
        } => {
            collect_called_names_expr(value, names);
            for (_, case_body) in cases {
                collect_called_names_expr(case_body, names);
            }
            collect_called_names_expr(default, names);
        }
        Expression::EnumVariant { payloads, .. } => {
            for payload in payloads {
                collect_called_names_expr(payload, names);
            }
        }
        Expression::Ascription { expr, .. } => collect_called_names_expr(expr, names),
        Expression::UseMacro { inner } | Expression::MacroCall { inner } => {
            collect_called_names_expr(inner, names)
        }
        Expression::Catch { body, .. } => {
            for statement in body {
                collect_called_names(statement, names);
            }
        }
        _ => {}
    }
}

/// Creates the copy of a generic function for one instantiation, and rewrites
/// the call that asked for it.
struct MonoCollector<'a> {
    generic_funcs: &'a HashMap<String, (Vec<String>, Statement)>,
    mono_names: HashMap<String, String>,
    created: Vec<Statement>,
}

impl<'a> MonoCollector<'a> {
    fn visit_call(&mut self, expr: &Expression) -> Option<String> {
        let Expression::Call { name, type_args, .. } = expr else {
            return None;
        };
        let canonical = crate::canonical_fn_name(name);
        let Some((type_params, func_stmt)) = self.generic_funcs.get(&canonical) else {
            return None;
        };
        if type_args.is_empty() || type_args.len() != type_params.len() {
            return None;
        }
        // A type argument that is still a type parameter has no layout, so
        // there is nothing to instantiate yet.
        if type_args.iter().any(|arg| is_generic_type(arg)) {
            return None;
        }
        let key = format!("{}/{:?}", canonical, type_args);
        if let Some(existing) = self.mono_names.get(&key) {
            return Some(existing.clone());
        }
        let mono_name = make_mono_name(&canonical, type_args);
        let mut cloned = func_stmt.clone();
        let bindings = make_type_bindings(type_params, type_args);
        substitute_generics_in_statement(&mut cloned, &bindings);
        if let Statement::Function {
            name: fn_name,
            type_params: tp,
            ..
        } = &mut cloned
        {
            *fn_name = mono_name.clone();
            tp.clear();
        }
        self.mono_names.insert(key, mono_name.clone());
        self.created.push(cloned);
        Some(mono_name)
    }

    fn walk_expr(&mut self, expr: &mut Expression) {
        match expr {
            Expression::Call { .. } => {
                let mono_name = self.visit_call(expr);
                if let Expression::Call { name, args, .. } = expr {
                    if let Some(mono_name) = mono_name {
                        *name = mono_name;
                    }
                    for arg in args.iter_mut() {
                        self.walk_expr(arg);
                    }
                }
            }
            Expression::BinaryOp { left, right, .. } => {
                self.walk_expr(left);
                self.walk_expr(right);
            }
            Expression::UnaryOp { operand, .. } => self.walk_expr(operand),
            Expression::NamedArg { value, .. } => self.walk_expr(value),
            Expression::List { elements, .. } | Expression::Tuple { elements, .. } => {
                for element in elements.iter_mut() {
                    self.walk_expr(element);
                }
            }
            Expression::Dict { entries, .. } => {
                for (key, value) in entries.iter_mut() {
                    self.walk_expr(key);
                    self.walk_expr(value);
                }
            }
            Expression::Index { target, index, .. } => {
                self.walk_expr(target);
                self.walk_expr(index);
            }
            Expression::MemberAccess { target, .. } => self.walk_expr(target),
            Expression::Closure { body, .. } => {
                for stmt in body.iter_mut() {
                    self.walk_statement(stmt);
                }
            }
            Expression::Reference { expr, .. } | Expression::Dereference { expr, .. } => {
                self.walk_expr(expr)
            }
            Expression::Box { value, .. } => self.walk_expr(value),
            Expression::Pipeline { input, stage, .. } => {
                self.walk_expr(input);
                self.walk_expr(stage);
            }
            Expression::Try { expr, .. } => self.walk_expr(expr),
            Expression::Ok { value, .. }
            | Expression::Err { value, .. }
            | Expression::Some { value, .. } => self.walk_expr(value),
            Expression::Match {
                value,
                cases,
                default,
                ..
            } => {
                self.walk_expr(value);
                for (_, case_body) in cases.iter_mut() {
                    self.walk_expr(case_body);
                }
                self.walk_expr(default);
            }
            Expression::EnumVariant { payloads, .. } => {
                for payload in payloads.iter_mut() {
                    self.walk_expr(payload);
                }
            }
            Expression::Ascription { expr, .. } => self.walk_expr(expr),
            Expression::UseMacro { inner } | Expression::MacroCall { inner } => {
                self.walk_expr(inner)
            }
            Expression::Catch { body, .. } => {
                for stmt in body.iter_mut() {
                    self.walk_statement(stmt);
                }
            }
            _ => {}
        }
    }

    fn walk_statement(&mut self, stmt: &mut Statement) {
        match stmt {
            Statement::Function { body, .. } => {
                for s in body.iter_mut() {
                    self.walk_statement(s);
                }
            }
            Statement::Impl { methods, .. } => {
                for m in methods.iter_mut() {
                    self.walk_statement(m);
                }
            }
            Statement::Let { value, .. } => {
                if let Some(expr) = value {
                    self.walk_expr(expr);
                }
            }
            Statement::LetTuple { value, .. } | Statement::Assignment { value, .. } => {
                self.walk_expr(value);
            }
            Statement::Return(Some(expr)) | Statement::Expression(expr) => {
                self.walk_expr(expr);
            }
            Statement::Drop { value } | Statement::Move { value, .. } => {
                self.walk_expr(value);
            }
            Statement::New { value, .. } | Statement::Own { value, .. } => {
                if let Some(expr) = value {
                    self.walk_expr(expr);
                }
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk_expr(condition);
                for s in then_branch.iter_mut() {
                    self.walk_statement(s);
                }
                if let Some(branch) = else_branch {
                    for s in branch.iter_mut() {
                        self.walk_statement(s);
                    }
                }
            }
            Statement::While { condition, body } => {
                self.walk_expr(condition);
                for s in body.iter_mut() {
                    self.walk_statement(s);
                }
            }
            Statement::For { iterable, body, .. } | Statement::Find { iterable, body, .. } => {
                self.walk_expr(iterable);
                for s in body.iter_mut() {
                    self.walk_statement(s);
                }
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                self.walk_expr(value);
                for (_, case_body) in cases.iter_mut() {
                    for s in case_body.iter_mut() {
                        self.walk_statement(s);
                    }
                }
                for s in default.iter_mut() {
                    self.walk_statement(s);
                }
            }
            Statement::Unsafe { body, .. } => {
                for s in body.iter_mut() {
                    self.walk_statement(s);
                }
            }
            _ => {}
        }
    }
}

/// Whether a type still carries a type parameter.
fn is_generic_type(data_type: &DataType) -> bool {
    match data_type {
        DataType::Generic(_) => true,
        DataType::Vector { element_type, .. } | DataType::Slice { element_type } => {
            is_generic_type(element_type)
        }
        DataType::Array { element_type, .. } => is_generic_type(element_type),
        DataType::Map {
            key_type,
            value_type,
        } => is_generic_type(key_type) || is_generic_type(value_type),
        DataType::Ref { inner } | DataType::RefMut { inner } | DataType::Pointer(inner) => {
            is_generic_type(inner)
        }
        DataType::Result { ok, err } => is_generic_type(ok) || is_generic_type(err),
        DataType::Maybe { inner } | DataType::Box { inner } => is_generic_type(inner),
        DataType::Closure {
            params,
            return_type,
        } => {
            params.iter().any(is_generic_type) || is_generic_type(return_type)
        }
        _ => false,
    }
}

/// Monomorphizes the generic structs and impl blocks.
fn monomorphize_generic_types(program: &mut Vec<Statement>) {
    let mut generic_structs: HashMap<String, Statement> = HashMap::new();
    let mut generic_impls: HashMap<String, Statement> = HashMap::new();
    let mut generic_impl_type_params: HashMap<String, Vec<String>> = HashMap::new();

    for stmt in program.iter() {
        match stmt {
            Statement::Type { name, type_params, .. } if !type_params.is_empty() => {
                let base = name
                    .split_once('[')
                    .map(|(b, _)| b.to_string())
                    .unwrap_or_else(|| name.clone());
                generic_structs.insert(base, stmt.clone());
            }
            Statement::Impl {
                type_name,
                type_params,
                ..
            } if !type_params.is_empty() => {
                let base = type_name
                    .split_once('[')
                    .map(|(b, _)| b.to_string())
                    .unwrap_or_else(|| type_name.clone());
                generic_impls.insert(base.clone(), stmt.clone());
                generic_impl_type_params.insert(base, type_params.clone());
            }
            _ => {}
        }
    }

    // Phase 2: Monomorphize generic impl blocks for concrete struct types
    if generic_impls.is_empty() && generic_structs.is_empty() {
        return;
    }

    let concrete_types = scan_concrete_struct_types(program);
    if concrete_types.is_empty() {
        return;
    }

    let mut impl_monos: Vec<Statement> = Vec::new();
    let mut typ_monos: Vec<Statement> = Vec::new();

    for (base_name, type_arg_sets) in &concrete_types {
        for type_args in type_arg_sets {
            if type_args.is_empty() {
                continue;
            }

            let bindings = make_type_bindings(
                generic_impl_type_params.get(base_name)
                    .or_else(|| generic_structs.get(base_name).and_then(|s| {
                        if let Statement::Type { type_params, .. } = s {
                            Some(type_params)
                        } else {
                            None
                        }
                    }))
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
                type_args,
            );

            // Monomorphize struct definition
            if let Some(struct_stmt) = generic_structs.get(base_name) {
                let mut mono = struct_stmt.clone();
                substitute_generics_in_statement(&mut mono, &bindings);
                if let Statement::Type { name, type_params, .. } = &mut mono {
                    *name = make_concrete_name(base_name, type_args);
                    type_params.clear();
                }
                typ_monos.push(mono);
            }

            // Monomorphize impl block
            if let Some(impl_stmt) = generic_impls.get(base_name) {
                let mut mono = impl_stmt.clone();
                substitute_generics_in_statement(&mut mono, &bindings);
                let concrete_type_name = make_concrete_name(base_name, type_args);
                if let Statement::Impl { type_name, type_params, .. } = &mut mono {
                    *type_name = concrete_type_name.clone();
                    type_params.clear();
                }
                // Rename methods: Box[T].get -> Box[i64].get
                rename_impl_methods(&mut mono, &concrete_type_name);
                impl_monos.push(mono);
            }
        }
    }

    program.extend(typ_monos);
    program.extend(impl_monos);
}

fn make_concrete_name(base: &str, type_args: &[DataType]) -> String {
    let args_str = type_args
        .iter()
        .map(|t| match t {
            DataType::StructNamed(s) => s.clone(),
            DataType::EnumNamed(s) => s.clone(),
            DataType::I64 => "i64".to_string(),
            DataType::I32 => "i32".to_string(),
            DataType::F64 => "f64".to_string(),
            DataType::F32 => "f32".to_string(),
            DataType::Bool => "bool".to_string(),
            DataType::Str => "str".to_string(),
            DataType::Char => "char".to_string(),
            DataType::None => "none".to_string(),
            _ => format!("{:?}", t),
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!("{}[{}]", base, args_str)
}

fn make_type_bindings(type_params: &[String], type_args: &[DataType]) -> HashMap<String, DataType> {
    let mut bindings = HashMap::new();
    for (i, param) in type_params.iter().enumerate() {
        if let Some(arg) = type_args.get(i) {
            bindings.insert(param.clone(), arg.clone());
        }
    }
    bindings
}

fn is_concrete_type(dt: &DataType) -> bool {
    match dt {
        DataType::Generic(_) => false,
        DataType::StructNamed(name) => {
            // A struct name with "[" indicates nested generics (e.g. "Box[i64]").
            // A bare word like "T" is a type parameter, not a concrete struct.
            name.contains('[')
        }
        _ => true,
    }
}

fn scan_concrete_struct_types(program: &[Statement]) -> HashMap<String, Vec<Vec<DataType>>> {
    let mut result: HashMap<String, Vec<Vec<DataType>>> = HashMap::new();
    for stmt in program {
        walk_types_in_statement(stmt, &mut |dt: &DataType| {
            if let DataType::StructNamed(name) = dt {
                if let Some((base, type_args)) = parse_type_args_from_name(name) {
                    if !type_args.is_empty() && !has_generic(&type_args)
                        && type_args.iter().all(|a| is_concrete_type(a))
                    {
                        let entry = result.entry(base.to_string()).or_default();
                        if !entry.contains(&type_args) {
                            entry.push(type_args);
                        }
                    }
                }
            }
        });
    }
    result
}

fn parse_type_args_from_name(name: &str) -> Option<(&str, Vec<DataType>)> {
    let trimmed = name.trim();
    let start = trimmed.find('[')?;
    if !trimmed.ends_with(']') {
        return None;
    }
    let base = trimmed[..start].trim();
    let inner = &trimmed[start + 1..trimmed.len() - 1];
    let args: Vec<DataType> = if inner.is_empty() {
        Vec::new()
    } else {
        inner.split(' ').filter(|s| !s.is_empty()).map(|s| {
            let trimmed = s.trim();
            match trimmed.to_lowercase().as_str() {
                "i64" => DataType::I64,
                "i32" => DataType::I32,
                "i128" => DataType::I128,
                "f64" => DataType::F64,
                "f32" => DataType::F32,
                "bool" => DataType::Bool,
                "str" => DataType::Str,
                "char" => DataType::Char,
                "none" => DataType::None,
                _ if trimmed.starts_with("Generic(") || trimmed.starts_with("generic(") => {
                    let name = trimmed.trim_start_matches("Generic(").trim_end_matches(')').trim();
                    DataType::Generic(name.to_string())
                }
                _ if trimmed.contains('[') => DataType::StructNamed(trimmed.to_string()),
                _ => DataType::StructNamed(trimmed.to_string()),
            }
        }).collect()
    };
    Some((base, args))
}

fn has_generic(type_args: &[DataType]) -> bool {
    type_args.iter().any(|dt| matches!(dt, DataType::Generic(_)))
}

fn walk_types_in_statement<F: FnMut(&DataType)>(stmt: &Statement, f: &mut F) {
    match stmt {
        Statement::Function { params, return_type, body, .. } => {
            for (_, pt) in params {
                f(pt);
            }
            f(return_type);
            for s in body {
                walk_types_in_statement(s, f);
            }
        }
        Statement::Let { data_type, value, .. } => {
            if *data_type != DataType::Unknown {
                f(data_type);
            }
            if let Some(expr) = value {
                walk_types_in_expression(expr, f);
            }
        }
        Statement::Assignment { value, .. } => {
            walk_types_in_expression(value, f);
        }
        Statement::Return(Some(expr)) => {
            walk_types_in_expression(expr, f);
        }
        Statement::Expression(expr) => {
            walk_types_in_expression(expr, f);
        }
        Statement::If { condition, then_branch, else_branch } => {
            walk_types_in_expression(condition, f);
            for s in then_branch {
                walk_types_in_statement(s, f);
            }
            if let Some(else_branch) = else_branch {
                for s in else_branch {
                    walk_types_in_statement(s, f);
                }
            }
        }
        Statement::While { condition, body } => {
            walk_types_in_expression(condition, f);
            for s in body {
                walk_types_in_statement(s, f);
            }
        }
        Statement::For { iterable, body, .. } => {
            walk_types_in_expression(iterable, f);
            for s in body {
                walk_types_in_statement(s, f);
            }
        }
        Statement::Find { iterable, body, .. } => {
            walk_types_in_expression(iterable, f);
            for s in body {
                walk_types_in_statement(s, f);
            }
        }
        Statement::Match { value, cases, default } => {
            walk_types_in_expression(value, f);
            for (_, case_body) in cases {
                for s in case_body {
                    walk_types_in_statement(s, f);
                }
            }
            for s in default {
                walk_types_in_statement(s, f);
            }
        }
        Statement::Impl { methods, .. } => {
            for m in methods {
                walk_types_in_statement(m, f);
            }
        }
        Statement::Type { fields, .. } => {
            for field in fields {
                walk_types_in_statement(field, f);
            }
        }
        _ => {}
    }
}

fn walk_types_in_expression<F: FnMut(&DataType)>(expr: &Expression, f: &mut F) {
    match expr {
        Expression::Call { args, data_type, type_args, .. } => {
            f(data_type);
            for ta in type_args {
                f(ta);
            }
            for arg in args {
                walk_types_in_expression(arg, f);
            }
        }
        Expression::BinaryOp { left, right, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(left, f);
            walk_types_in_expression(right, f);
        }
        Expression::UnaryOp { operand, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(operand, f);
        }
        Expression::NamedArg { value, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(value, f);
        }
        Expression::Identifier(ident) => {
            f(&ident.data_type);
        }
        Expression::Literal { .. } => {}
        Expression::List { elements, element_type, data_type } => {
            f(data_type);
            f(element_type);
            for el in elements {
                walk_types_in_expression(el, f);
            }
        }
        Expression::Dict { entries, key_type, value_type, data_type } => {
            f(data_type);
            f(key_type);
            f(value_type);
            for (k, v) in entries {
                walk_types_in_expression(k, f);
                walk_types_in_expression(v, f);
            }
        }
        Expression::Tuple { elements, data_type } => {
            f(data_type);
            for el in elements {
                walk_types_in_expression(el, f);
            }
        }
        Expression::Index { target, index, data_type } => {
            f(data_type);
            walk_types_in_expression(target, f);
            walk_types_in_expression(index, f);
        }
        Expression::MemberAccess { target, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(target, f);
        }
        Expression::Closure { params, return_type, body, .. } => {
            f(return_type);
            for (_, pt) in params {
                f(pt);
            }
            for s in body {
                walk_types_in_statement(s, f);
            }
        }
        Expression::Reference { expr: inner, data_type, .. }
        | Expression::Dereference { expr: inner, data_type } => {
            f(data_type);
            walk_types_in_expression(inner, f);
        }
        Expression::Match { value, cases, default, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(value, f);
            for (_, body) in cases {
                walk_types_in_expression(body, f);
            }
            walk_types_in_expression(default, f);
        }
        Expression::EnumVariant { data_type, payloads, .. } => {
            f(data_type);
            for p in payloads {
                walk_types_in_expression(p, f);
            }
        }
        Expression::EnumVariantPath { data_type, .. } => {
            f(data_type);
        }
        Expression::Ok { value, data_type }
        | Expression::Err { value, data_type }
        | Expression::Some { value, data_type } => {
            f(data_type);
            walk_types_in_expression(value, f);
        }
        Expression::Box { value, data_type } => {
            f(data_type);
            walk_types_in_expression(value, f);
        }
        Expression::Pipeline { input, stage, data_type, .. } => {
            f(data_type);
            walk_types_in_expression(input, f);
            walk_types_in_expression(stage, f);
        }
        Expression::Try { expr: inner, data_type } => {
            f(data_type);
            walk_types_in_expression(inner, f);
        }
        Expression::Ascription { expr, target, data_type, .. } => {
            f(data_type);
            f(target);
            walk_types_in_expression(expr, f);
        }
        Expression::UseMacro { inner } => {
            walk_types_in_expression(inner, f);
        }
        Expression::MacroCall { inner } => {
            walk_types_in_expression(inner, f);
        }
        Expression::Catch { data_type, .. } => {
            f(data_type);
        }
    }
}

fn rename_impl_methods(impl_stmt: &mut Statement, concrete_type_name: &str) {
    if let Statement::Impl { methods, .. } = impl_stmt {
        for method in methods.iter_mut() {
            if let Statement::Function { name, .. } = method {
                if let Some((owner, method_name)) = name.split_once('.') {
                    if owner.contains('[') {
                        *name = format!("{}.{}", concrete_type_name, method_name);
                    }
                }
            }
        }
    }
}

// ====== Existing free-function monomorphization code (unchanged below) ======

fn make_mono_name(name: &str, type_args: &[DataType]) -> String {
    let args_str = type_args
        .iter()
        .map(|t| match t {
            DataType::StructNamed(s) => s.replace(|c: char| !c.is_alphanumeric(), "_"),
            DataType::EnumNamed(s) => s.replace(|c: char| !c.is_alphanumeric(), "_"),
            DataType::I64 => "i64".to_string(),
            DataType::I32 => "i32".to_string(),
            DataType::F64 => "f64".to_string(),
            DataType::F32 => "f32".to_string(),
            DataType::Bool => "bool".to_string(),
            DataType::Str => "str".to_string(),
            DataType::Char => "char".to_string(),
            DataType::None => "none".to_string(),
            _ => format!("{:?}", t).replace(|c: char| !c.is_alphanumeric(), "_"),
        })
        .collect::<Vec<_>>()
        .join("_");
    format!("{}__{}", name, args_str)
}

fn substitute_generics_in_statement(stmt: &mut Statement, bindings: &HashMap<String, DataType>) {
    match stmt {
        Statement::Function {
            params,
            return_type,
            body,
            ..
        } => {
                for (_, param_type) in params.iter_mut() {
                    *param_type = subst(param_type.clone(), bindings);
                }
                *return_type = subst(return_type.clone(), bindings);
                for s in body.iter_mut() {
                    substitute_generics_in_statement(s, bindings);
                }
        }
        Statement::Let { data_type, value, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            if let Some(expr) = value {
                substitute_generics_in_expression(expr, bindings);
            }
        }
        Statement::Assignment { target: _, value, .. } => {
            substitute_generics_in_expression(value, bindings);
        }
        Statement::Return(expr) => {
            if let Some(expr) = expr {
                substitute_generics_in_expression(expr, bindings);
            }
        }
        Statement::Expression(expr) => {
            substitute_generics_in_expression(expr, bindings);
        }
        Statement::If {
            condition,
            then_branch,
            else_branch,
        } => {
            substitute_generics_in_expression(condition, bindings);
            for s in then_branch.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
            if let Some(else_branch) = else_branch {
                for s in else_branch.iter_mut() {
                    substitute_generics_in_statement(s, bindings);
                }
            }
        }
        Statement::While { condition, body } => {
            substitute_generics_in_expression(condition, bindings);
            for s in body.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
        }
        Statement::For { iterable, body, .. } => {
            substitute_generics_in_expression(iterable, bindings);
            for s in body.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
        }
        Statement::Find { iterable, body, .. } => {
            substitute_generics_in_expression(iterable, bindings);
            for s in body.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
        }
        Statement::Match { value, cases, default } => {
            substitute_generics_in_expression(value, bindings);
            for (_, case_body) in cases.iter_mut() {
                for s in case_body.iter_mut() {
                    substitute_generics_in_statement(s, bindings);
                }
            }
            for s in default.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
        }
        Statement::Impl { methods, .. } => {
            for m in methods.iter_mut() {
                substitute_generics_in_statement(m, bindings);
            }
        }
        Statement::Type { fields, .. } => {
            for f in fields.iter_mut() {
                substitute_generics_in_statement(f, bindings);
            }
        }
        _ => {}
    }
}

fn substitute_generics_in_expression(expr: &mut Expression, bindings: &HashMap<String, DataType>) {
    match expr {
        Expression::Call {
            name: _,
            type_args,
            args,
            data_type,
            ..
        } => {
            *data_type = subst(data_type.clone(), bindings);
            for ta in type_args.iter_mut() {
                *ta = subst(ta.clone(), bindings);
            }
            for arg in args.iter_mut() {
                substitute_generics_in_expression(arg, bindings);
            }
        }
        Expression::BinaryOp { left, right, data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(left, bindings);
            substitute_generics_in_expression(right, bindings);
        }
        Expression::UnaryOp { operand, data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(operand, bindings);
        }
        Expression::NamedArg { value, data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(value, bindings);
        }
        Expression::Identifier(ident) => {
            ident.data_type = subst(ident.data_type.clone(), bindings);
        }
        Expression::Literal { .. } => {}
        Expression::List {
            elements,
            element_type,
            data_type,
        } => {
            *element_type = subst(element_type.clone(), bindings);
            *data_type = subst(data_type.clone(), bindings);
            for el in elements.iter_mut() {
                substitute_generics_in_expression(el, bindings);
            }
        }
        Expression::Dict {
            entries,
            key_type,
            value_type,
            data_type,
        } => {
            *key_type = subst(key_type.clone(), bindings);
            *value_type = subst(value_type.clone(), bindings);
            *data_type = subst(data_type.clone(), bindings);
            for (k, v) in entries.iter_mut() {
                substitute_generics_in_expression(k, bindings);
                substitute_generics_in_expression(v, bindings);
            }
        }
        Expression::Tuple { elements, data_type } => {
            *data_type = subst(data_type.clone(), bindings);
            for el in elements.iter_mut() {
                substitute_generics_in_expression(el, bindings);
            }
        }
        Expression::Index {
            target,
            index,
            data_type,
        } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(target, bindings);
            substitute_generics_in_expression(index, bindings);
        }
        Expression::MemberAccess { target, data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(target, bindings);
        }
        Expression::Closure {
            params,
            return_type,
            body,
            ..
        } => {
            for (_, pt) in params.iter_mut() {
                *pt = subst(pt.clone(), bindings);
            }
            *return_type = subst(return_type.clone(), bindings);
            for s in body.iter_mut() {
                substitute_generics_in_statement(s, bindings);
            }
        }
        Expression::Reference { expr: inner, data_type, .. } | Expression::Dereference { expr: inner, data_type } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(inner, bindings);
        }
        Expression::Match {
            value,
            cases,
            default,
            data_type,
            ..
        } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(value, bindings);
            for (_, body) in cases.iter_mut() {
                substitute_generics_in_expression(body, bindings);
            }
            substitute_generics_in_expression(default, bindings);
        }
        Expression::EnumVariant { data_type, payloads, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            for p in payloads.iter_mut() {
                substitute_generics_in_expression(p, bindings);
            }
        }
        Expression::EnumVariantPath { data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
        }
        Expression::Ok { value, data_type }
        | Expression::Err { value, data_type }
        | Expression::Some { value, data_type } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(value, bindings);
        }
        Expression::Box { value, data_type } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(value, bindings);
        }
        Expression::Pipeline { input, stage, data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(input, bindings);
            substitute_generics_in_expression(stage, bindings);
        }
        Expression::Try { expr: inner, data_type } => {
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(inner, bindings);
        }
        Expression::Ascription { expr, target, data_type, .. } => {
            *target = subst(target.clone(), bindings);
            *data_type = subst(data_type.clone(), bindings);
            substitute_generics_in_expression(expr, bindings);
        }
        Expression::UseMacro { inner } => {
            substitute_generics_in_expression(inner, bindings);
        }
        Expression::MacroCall { inner } => {
            substitute_generics_in_expression(inner, bindings);
        }
        Expression::Catch { data_type, .. } => {
            *data_type = subst(data_type.clone(), bindings);
        }
    }
}

fn subst(dt: DataType, bindings: &HashMap<String, DataType>) -> DataType {
    match dt {
        DataType::Generic(name) => bindings.get(&name).cloned().unwrap_or(DataType::Unknown),
        DataType::Vector {
            element_type,
            dynamic,
        } => DataType::Vector {
            element_type: Box::new(subst(*element_type, bindings)),
            dynamic,
        },
        DataType::Map {
            key_type,
            value_type,
        } => DataType::Map {
            key_type: Box::new(subst(*key_type, bindings)),
            value_type: Box::new(subst(*value_type, bindings)),
        },
        DataType::Array { element_type, size } => DataType::Array {
            element_type: Box::new(subst(*element_type, bindings)),
            size,
        },
        DataType::Slice { element_type } => DataType::Slice {
            element_type: Box::new(subst(*element_type, bindings)),
        },
        DataType::Ref { inner } => DataType::Ref {
            inner: Box::new(subst(*inner, bindings)),
        },
        DataType::RefMut { inner } => DataType::RefMut {
            inner: Box::new(subst(*inner, bindings)),
        },
        DataType::Result { ok, err } => DataType::Result {
            ok: Box::new(subst(*ok, bindings)),
            err: Box::new(subst(*err, bindings)),
        },
        DataType::Maybe { inner } => DataType::Maybe {
            inner: Box::new(subst(*inner, bindings)),
        },
        other => other,
    }
}
