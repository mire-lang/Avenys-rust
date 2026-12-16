use super::*;
use crate::avens::config::{PanicStrategy, RuntimeTier};
use crate::canonical_fn_name;
use crate::parser::ast::{AssignmentTarget, DataType, Expression, Literal, Program, Statement};
use std::collections::HashMap;
use std::collections::HashSet;

mod collections;
mod catch;
mod decl;
mod dyn_object;
mod expr;
mod expr_collections;
mod expr_values;
mod iteration;
mod lang_item;
mod pattern;
mod scope;
mod stmt;
mod types;

struct MirLower {
    func: MirFunction,
    next_temp: usize,
    vars: HashMap<String, usize>,
    var_types: HashMap<String, DataType>,
    /// Runtime tier: None means no runtime support (no rt_panic_loc etc.)
    runtime_tier: RuntimeTier,
    /// What a panic does: abort (default) or unwind.
    ///
    /// The strategy decides whether the scopes of the function register what
    /// they own. A build that aborts on a panic releases nothing on the way
    /// out, so it has no use for the registration.
    panic_strategy: PanicStrategy,
    /// Module-level `set`/`let` bindings, lowered as true globals so they are
    /// visible from every function (not just `main`). The legacy backend kept
    /// these in a single cross-function `self.vars` map; the MIR path must
    /// model them explicitly.
    globals: HashMap<String, DataType>,
    struct_types: HashMap<String, Vec<(String, DataType)>>,
    enum_types: HashMap<String, Vec<(String, usize)>>,
    /// Per-variant payload layouts: "Enum.Variant" -> [(payload_name, DataType), ...].
    enum_payloads: HashMap<String, Vec<(String, DataType)>>,
    bare_to_qualified: HashMap<String, String>,
    function_names: HashSet<String>,
    /// The names of the extern functions the program declares.
    ///
    /// An extern declaration is an exact name: a module that declares
    /// `extern fn poll` calls the C library with that name, and the bare
    /// name map must not carry the call to a module function that happens
    /// to have the same last component.
    extern_fn_names: HashSet<String>,
    /// The arguments of every extern function the program declares.
    ///
    /// The arguments say what crosses the boundary with C, and a callback
    /// among them is written as a trampoline rather than as a closure.
    extern_signatures: HashMap<String, Vec<DataType>>,
    /// The parameters of every function the program defines.
    ///
    /// The call site needs them to know whether an argument is passed by
    /// value or by reference. A value of a type with a single owner -- a
    /// vector, a map, a box -- is moved into the call when the parameter
    /// takes it by value: the callee owns it from then on, and the caller
    /// must not release it a second time.
    function_signatures: HashMap<String, Vec<DataType>>,
    method_map: HashMap<String, HashMap<String, String>>,
    /// The parent of every type that extends another: "Dog" -> "Animal".
    ///
    /// The child inherits the methods of the parent, and `super.method()`
    /// reaches the one of the parent.
    struct_parents: HashMap<String, String>,
    /// The type of the implementation being lowered, when the method belongs
    /// to an `impl`.
    current_impl_type: Option<String>,
    /// The skill of the implementation being lowered, when the implementation
    /// is of a skill.
    current_impl_trait: Option<String>,
    /// The methods of every skill implementation: (skill, type) -> method ->
    /// symbol. The operator of a type reaches the method of its skill here,
    /// and not any method of the same name.
    skill_methods: HashMap<(String, String), HashMap<String, SkillMethod>>,
    /// The methods of every skill, in declaration order: "Printable" ->
    /// [render, ...]. The order is the layout of a trait object's vtable, so
    /// the construction site and the call site have to agree on it.
    trait_methods: HashMap<String, Vec<crate::parser::ast::TraitMethodSig>>,
    current_block: usize,
    /// Stack of enclosing loop targets as `(continue_target, break_target)`
    /// block indices, used by `Statement::Break`/`Statement::Continue` lowering.
    ///
    /// The third number is how many scopes were open when the loop opened.
    /// A `break` leaves the scopes the loop opened behind, and the frames
    /// they registered with the runtime have to be given back.
    loop_stack: Vec<(usize, usize, usize)>,
    closure_functions: Vec<MirFunction>,
    closure_counter: usize,
    /// The callbacks that cross the boundary with C.
    c_trampolines: Vec<MirCTrampoline>,
    /// The number of trampolines written so far, so that two of them never
    /// share a symbol.
    c_trampoline_counter: usize,
    filename: String,
    /// Function locals holding an owned pointer, in declaration order, so scope
    /// exit can release them.
    ///
    /// Without this, an owned value that goes out of scope without being
    /// rebound or explicitly dropped is never released: `Return` did not clean
    /// up, and neither did the end of a loop body. A function that built a
    /// vector and returned a number leaked the vector on every call, which is
    /// what made the C2 allocation kernel grow without bound.
    ///
    /// The set is declaration-ordered, not a map, so emission order is
    /// deterministic.
    /// Stack of open scopes, innermost last. Each entry is the set of owned
    /// locals declared directly in that scope.
    ///
    /// A stack rather than a single set because scopes nest. A loop body inside
    /// a loop body inside a function is three scopes; releasing the innermost
    /// one must not discard what the enclosing scopes still own. A single set
    /// with a `clear` on entry loses the outer scopes' locals, and the release
    /// then runs at the inner scope's exit — freeing a list that the next
    /// outer iteration is about to push into.
    scope_stack: Vec<ScopeFrame>,
    /// The slots whose value was moved to a callee.
    ///
    /// A call that takes a value of a type with a single owner -- a vector, a
    /// map, a box -- takes it over: the callee owns it from then on, and the
    /// caller must not release it a second time. The slot is emptied when the
    /// move happens, so the release of the slot finds nothing to free.
    ///
    /// The record is per slot and not per name. A name says nothing about
    /// which value it holds: the same name may hold a moved-out value in one
    /// branch and a fresh one in the next, and only the slot tells the two
    /// apart. A binding that was rebound gets its new value back, because the
    /// rebind puts a value in the slot that belongs to it.
    moved_slots: HashSet<usize>,
    /// The slots whose value somebody else keeps.
    ///
    /// A struct that stores a value in one of its fields, a global that holds
    /// it, or a caller that received it back: the holder of it is reading it,
    /// and the scope that owns the slot must not release it. The value stays
    /// with its holder until the holder lets it go, so the mark stays until
    /// the slot holds a value of its own again.
    kept_slots: HashSet<usize>,
    /// The slots of the parameters that hold the value of the caller.
    ///
    /// A string and an atomic cell count their holders, so a parameter of
    /// one of those types does not take the value over: the callee borrows
    /// what the caller has, and the caller keeps reading it. The slot of
    /// such a parameter must not release the value it was given — a rebind
    /// of the parameter would free the string the caller still holds — and
    /// the value a rebind stores is owned by the callee from then on.
    borrowed_param_slots: HashSet<usize>,
    /// The scopes of the function being lowered that own values, with what
    /// each one owns.
    ///
    /// The list is what the drop glue of an unwinding panic is made of. The
    /// backend writes a release for every entry, and the runtime calls it
    /// when a panic travels through the scope.
    unwind_scopes: Vec<MirUnwindScope>,
    /// The number the next scope gets.
    next_unwind_scope: usize,
    /// The catchers that are open in this function.
    ///
    /// A catcher is a point a panic may come back to, and it lives in the
    /// frame that opened it. A `return`, a `break`, or a `continue` that
    /// leaves the body of a `catch` leaves the catcher behind, and a catcher
    /// whose frame is gone would take a later panic into nothing. So the
    /// count says how many catchers have to be closed on the way out.
    ///
    /// The count is per function: the body of a `catch` is a block of the
    /// function that holds it, not a function of its own.
    catch_depth: usize,
}

/// One lexical scope's owned locals plus the escape/block state for that scope.
#[derive(Default)]
pub(crate) struct ScopeFrame {
    owned_locals: Vec<(String, usize, DataType)>,
    /// Set when a `break`, `continue`, or `return` makes a straight-line walk
    /// over the remaining statements unsound.
    blocked: bool,
    /// The number of this scope, when the build unwinds on a panic.
    ///
    /// The number is what the registration names: the backend writes one
    /// release per scope, and the registration points at it.
    unwind_id: usize,
    /// Where the scope opens: the block and the place in it.
    ///
    /// The registration goes here, at the head of the scope, and not at the
    /// end: a panic may happen before the scope's first value exists, and
    /// the frame has to be open for the whole of the scope.
    entry_block: usize,
    entry_index: usize,
}

// Family metric counter (u32: passed, u32: failed, u32: filtered,
// Vec<String>: families with warnings, u64: peak RAM, u128: peak time,
// f64: peak CPU). Flat record so clippy::type_complexity stays off.
type RawStructMap = HashMap<String, (Option<String>, Vec<(String, DataType)>)>;
fn extract_struct_types(
    program: &Program,
    instantiations: &crate::types::generics::GenericInstantiations,
) -> HashMap<String, Vec<(String, DataType)>> {
    let mut raw: RawStructMap = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Type {
            name,
            fields,
            parent,
            ..
        } = stmt
        {
            let mut field_list = Vec::new();
            for f in fields {
                if let Statement::Let {
                    name, data_type, ..
                } = f
                {
                    field_list.push((name.clone(), data_type.clone()));
                }
            }
            raw.insert(name.clone(), (parent.clone(), field_list));
        }
    }
    fn flatten(
        name: &str,
        raw: &RawStructMap,
        seen: &mut HashSet<String>,
    ) -> Vec<(String, DataType)> {
        if !seen.insert(name.to_string()) {
            return Vec::new();
        }
        let mut fields = Vec::new();
        if let Some((Some(parent), _)) = raw.get(name) {
            let parent_fields = flatten(parent, raw, seen);
            fields.extend(parent_fields);
        }
        if let Some((_, own)) = raw.get(name) {
            for f in own {
                if !fields.iter().any(|(n, _)| *n == f.0) {
                    fields.push(f.clone());
                }
            }
        }
        fields
    }
    let mut result = HashMap::new();
    let names: Vec<String> = raw.keys().cloned().collect();
    for name in &names {
        let mut seen = HashSet::new();
        result.insert(name.clone(), flatten(name, &raw, &mut seen));
    }
    // Enum variants are lowered as tagged structs: the discriminant is always the
    // first (i64) field, followed by the variant's payload fields.
    for stmt in &program.statements {
        if let Statement::Enum { name, variants, .. } = stmt {
            for variant in variants {
                let mut fields = vec![("__discriminant".to_string(), DataType::I64)];
                for (pname, ptype) in variant.payload_names.iter().zip(variant.data_types.iter()) {
                    fields.push((pname.clone(), ptype.clone()));
                }
                result.insert(format!("{}.{}", name, variant.name), fields);
            }
        }
    }
    // A concrete instantiation of a generic aggregate has a layout of its own:
    // `Box[str]` stores a pointer where `Box[i64]` stores an integer. The
    // instance is registered under its full name, and field access looks that
    // name up before falling back to the declaration.
    for stmt in &program.statements {
        if let Statement::Type {
            name,
            type_params,
            fields,
            parent,
            ..
        } = stmt
        {
            let Some(instances) = instantiations.structs.get(name) else {
                continue;
            };
            for instance in instances {
                let bindings = crate::types::generics::bindings_for(type_params, &instance.args);
                let mut field_list = Vec::new();
                if let Some(parent) = parent {
                    let mut seen = HashSet::new();
                    for (field_name, field_type) in flatten(parent, &raw, &mut seen) {
                        field_list.push((
                            field_name,
                            crate::types::generics::substitute(&field_type, &bindings),
                        ));
                    }
                }
                for field in fields {
                    if let Statement::Let {
                        name, data_type, ..
                    } = field
                    {
                        let substituted = crate::types::generics::substitute(data_type, &bindings);
                        if let Some(existing) = field_list.iter_mut().find(|(n, _)| n == name) {
                            existing.1 = substituted;
                        } else {
                            field_list.push((name.clone(), substituted));
                        }
                    }
                }
                result.insert(instance.name.clone(), field_list);
            }
        }
    }
    for stmt in &program.statements {
        if let Statement::Enum {
            name,
            type_params,
            variants,
            ..
        } = stmt
        {
            let Some(instances) = instantiations.enums.get(name) else {
                continue;
            };
            for instance in instances {
                let bindings = crate::types::generics::bindings_for(type_params, &instance.args);
                for variant in variants {
                    let mut fields = vec![("__discriminant".to_string(), DataType::I64)];
                    for (pname, ptype) in
                        variant.payload_names.iter().zip(variant.data_types.iter())
                    {
                        fields.push((
                            pname.clone(),
                            crate::types::generics::substitute(ptype, &bindings),
                        ));
                    }
                    result.insert(format!("{}.{}", instance.name, variant.name), fields);
                }
            }
        }
    }
    result
}

fn extract_enum_types(program: &Program) -> HashMap<String, Vec<(String, usize)>> {
    let mut enum_types = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Enum { name, variants, .. } = stmt {
            let mapped: Vec<(String, usize)> = variants
                .iter()
                .enumerate()
                .map(|(i, v)| (v.name.clone(), i))
                .collect();
            enum_types.insert(name.clone(), mapped);
        }
    }
    enum_types
}

fn extract_enum_payloads(
    program: &Program,
    instantiations: &crate::types::generics::GenericInstantiations,
) -> HashMap<String, Vec<(String, DataType)>> {
    let mut payloads = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Enum { name, variants, .. } = stmt {
            for variant in variants {
                let fields: Vec<(String, DataType)> = variant
                    .payload_names
                    .iter()
                    .zip(variant.data_types.iter())
                    .map(|(n, t)| (n.clone(), t.clone()))
                    .collect();
                payloads.insert(format!("{}.{}", name, variant.name), fields);
            }
        }
    }
    // The payload of an instantiated variant is stored at the instantiated
    // type, not at the declaration's `T`.
    for stmt in &program.statements {
        if let Statement::Enum {
            name,
            type_params,
            variants,
            ..
        } = stmt
        {
            let Some(instances) = instantiations.enums.get(name) else {
                continue;
            };
            for instance in instances {
                let bindings = crate::types::generics::bindings_for(type_params, &instance.args);
                for variant in variants {
                    let fields: Vec<(String, DataType)> = variant
                        .payload_names
                        .iter()
                        .zip(variant.data_types.iter())
                        .map(|(n, t)| (n.clone(), crate::types::generics::substitute(t, &bindings)))
                        .collect();
                    payloads.insert(format!("{}.{}", instance.name, variant.name), fields);
                }
            }
        }
    }
    payloads
}

/// The methods of every skill, in declaration order.
///
/// The order is the layout of a trait object's vtable: the construction site
/// fills the slots in this order, and the call site reads the slot of the
/// method it calls.
fn extract_trait_methods(
    program: &Program,
) -> HashMap<String, Vec<crate::parser::ast::TraitMethodSig>> {
    let mut map: HashMap<String, Vec<crate::parser::ast::TraitMethodSig>> = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Skill { name, methods, .. } = stmt {
            map.insert(name.clone(), methods.clone());
        }
    }
    // The skills the compiler knows are part of the language, so a trait
    // object of one of them has a vtable even when the program never
    // declares the skill.
    for (skill, methods) in crate::types::iteration::iteration_skills() {
        map.entry(skill.to_string()).or_insert(methods);
    }
    map
}

fn extract_method_map(program: &Program) -> HashMap<String, HashMap<String, String>> {    let mut map: HashMap<String, HashMap<String, String>> = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Impl {
            type_name, methods, ..
        } = stmt
        {
            let norm = type_name
                .split_once('[')
                .map(|(b, _)| b.to_string())
                .unwrap_or_else(|| type_name.clone());
            let entry = map.entry(norm).or_default();
            for method in methods {
                if let Statement::Function { name, .. } = method {
                    // The declaration may use the hierarchical separator
                    // (`pub fn is::some`); a call site arrives dotted
                    // (`value.is.some`), and the MIR symbol is dotted too.
                    let method_name = canonical_fn_name(name);
                    entry.insert(
                        method_name.clone(),
                        format!("{}.{}", canonical_fn_name(type_name), method_name),
                    );
                }
            }
        }
    }
    map
}

/// The parameters of every function the program defines.
///
/// The key is the name a call site resolves to: the dotted name of a
/// function (`vec.push.i64`) and `Type.method` for a method, the same
/// convention `extract_method_map` uses for the symbol of a method.
///
/// The parameters say whether an argument is passed by value or by
/// reference, and that decides who owns the value afterwards. A parameter
/// of a type with a single owner -- a vector, a map, a box -- takes the
/// value over: the caller moves it into the call and must not release it
/// again.
fn extract_function_signatures(program: &Program) -> HashMap<String, Vec<DataType>> {
    let mut map: HashMap<String, Vec<DataType>> = HashMap::new();
    for stmt in &program.statements {
        match stmt {
            Statement::Function { name, params, .. } => {
                map.insert(
                    canonical_fn_name(name),
                    params.iter().map(|(_, ty)| ty.clone()).collect(),
                );
            }
            Statement::Impl {
                type_name, methods, ..
            } => {
                for method in methods {
                    if let Statement::Function { name, params, .. } = method {
                        map.insert(
                            format!(
                                "{}.{}",
                                canonical_fn_name(type_name),
                                canonical_fn_name(name)
                            ),
                            params.iter().map(|(_, ty)| ty.clone()).collect(),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    map
}

/// The parent of every type that extends another.
///
/// The child inherits the methods of the parent, and `super.method()`
/// reaches the one of the parent.
fn extract_struct_parents(program: &Program) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Type {
            name,
            parent: Some(parent),
            ..
        } = stmt
        {
            map.insert(name.clone(), parent.clone());
        }
    }
    map
}

#[cfg(test)]
mod function_signature_tests {
    use super::extract_function_signatures;
    use crate::parser::ast::{DataType, Program, Statement, Visibility};

    fn function(name: &str, params: Vec<(&str, DataType)>) -> Statement {
        Statement::Function {
            name: name.to_string(),
            attributes: vec![],
            type_params: vec![],
            type_param_bounds: vec![],
            params: params
                .into_iter()
                .map(|(pname, ptype)| (pname.to_string(), ptype))
                .collect(),
            body: vec![],
            return_type: DataType::None,
            visibility: Visibility::Public,
            is_method: false,
            is_override: false,
            name_line: 1,
            name_column: 1,
        }
    }

    #[test]
    fn reads_the_parameters_of_every_function() {
        let vector = DataType::Vector {
            element_type: Box::new(DataType::I64),
            dynamic: true,
        };
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![function(
                "vec::push::i64",
                vec![("list", vector.clone()), ("value", DataType::I64)],
            )],
        };

        let signatures = extract_function_signatures(&program);
        let params = signatures
            .get("vec.push.i64")
            .expect("the dotted name of the function");
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], vector);
        assert_eq!(params[1], DataType::I64);
    }

    #[test]
    fn reads_the_parameters_of_a_method() {
        // A method is reached through the symbol `Type.method`, the same name
        // the call site resolves to.
        let program = Program {
            file_attributes: vec![],
            annotations: vec![],
            statements: vec![Statement::Impl {
                trait_name: None,
                type_name: "Counter".to_string(),
                type_params: vec![],
                type_param_bounds: vec![],
                methods: vec![function(
                    "add",
                    vec![("self", DataType::Unknown), ("by", DataType::I64)],
                )],
            }],
        };

        let signatures = extract_function_signatures(&program);
        let params = signatures
            .get("Counter.add")
            .expect("the symbol of the method");
        assert_eq!(params.len(), 2);
        assert_eq!(params[1], DataType::I64);
    }
}

/// The implementation of a method of a skill.
#[derive(Debug, Clone)]
pub(crate) struct SkillMethod {
    pub symbol: String,
    pub return_type: DataType,
}

/// The methods of every skill implementation: (skill, type) -> method -> impl.
///
/// The map is keyed by the skill as well as by the type, because an operator
/// reaches the method of its skill and not any method of the same name: a
/// type may have an inherent `add` method that has nothing to do with the
/// addition of the type.
fn extract_skill_method_map(
    program: &Program,
) -> HashMap<(String, String), HashMap<String, SkillMethod>> {
    let mut map: HashMap<(String, String), HashMap<String, SkillMethod>> = HashMap::new();
    for stmt in &program.statements {
        if let Statement::Impl {
            trait_name: Some(trait_name),
            type_name,
            methods,
            ..
        } = stmt
        {
            let norm = type_name
                .split_once('[')
                .map(|(b, _)| b.to_string())
                .unwrap_or_else(|| type_name.clone());
            let entry = map
                .entry((trait_name.clone(), norm))
                .or_default();
            for method in methods {
                if let Statement::Function {
                    name,
                    return_type,
                    ..
                } = method
                {
                    let method_name = canonical_fn_name(name);
                    entry.insert(
                        method_name.clone(),
                        SkillMethod {
                            symbol: format!("{}.{}", canonical_fn_name(type_name), method_name),
                            return_type: return_type.clone(),
                        },
                    );
                }
            }
        }
    }
    map
}

fn extract_bare_name_map(
    _program: &Program,
    seen_functions: &std::collections::HashSet<String>,
) -> HashMap<String, String> {
    // Builtin names that should NOT be shadowed by qualified module functions.
    // The str() builtin converts values to string; get.str(list, index) from
    // kioto/lists/get.mire has a different arity and would produce wrong code.
    let builtin_names: &[&str] = &["str"];
    let mut map = HashMap::new();
    for name in seen_functions.iter() {
        if let Some((_, bare)) = name.rsplit_once('.') {
            if seen_functions.contains(bare) {
                continue;
            }
            if builtin_names.contains(&bare) {
                continue;
            }
            if !map.contains_key(bare) {
                map.insert(bare.to_string(), name.clone());
            }
        }
    }
    map
}

/// Resolve the MIR type of a module-level `set`/`let` binding so it can be
/// lowered as a true global. Uses the explicit annotation when present,
/// otherwise infers from a simple literal.
fn top_level_global_type(stmt: &Statement) -> Option<DataType> {
    match stmt {
        Statement::Let {
            data_type, value, ..
        } => {
            if *data_type != DataType::Unknown {
                return Some(data_type.clone());
            }
            value.as_ref().and_then(infer_literal_type)
        }
        Statement::Assignment { value, .. } => infer_literal_type(value),
        _ => None,
    }
}

/// Only primitive (value) types can be modelled as true MIR globals in this
/// backend: they map directly to an SSA `load`/`store` of the global pointer.
/// Aggregate types (structs, vectors, lists, maps) are lowered as main-prologue
/// locals instead, because their values are pointer-based in this ABI and a bare
/// `store` of an SSA aggregate does not initialize the global correctly.
/// Enum values are pointers to heap-allocated tagged structs (like `str`), so
/// they are safe to store into a true global.
fn is_global_compatible(ty: &DataType) -> bool {
    matches!(
        ty,
        DataType::I64
            | DataType::I32
            | DataType::F64
            | DataType::F32
            | DataType::Bool
            | DataType::Char
            | DataType::Str
            | DataType::None
            | DataType::EnumNamed(_)
    )
}

fn infer_literal_type(expr: &Expression) -> Option<DataType> {
    match expr {
        Expression::Literal { lit, .. } => Some(match lit {
            Literal::Int(_) => DataType::I64,
            Literal::Float(_) => DataType::F64,
            Literal::Char(_) => DataType::Char,
            Literal::Str(_) => DataType::Str,
            Literal::Bool(_) => DataType::Bool,
            Literal::None => DataType::None,
            _ => return None,
        }),
        _ => None,
    }
}

pub fn lower_program(program: &Program) -> MirProgram {
    lower_program_with_filename(program, "", RuntimeTier::Minimal, PanicStrategy::Abort)
}

pub fn lower_program_with_filename(
    program: &Program,
    filename: &str,
    runtime_tier: RuntimeTier,
    panic_strategy: PanicStrategy,
) -> MirProgram {
    let mut functions = Vec::new();
    let mut entry_point = None;
    let mut extern_functions = Vec::new();
    let mut extern_libs = Vec::new();
    let mut seen_functions = HashSet::new();
    let instantiations = crate::types::generics::collect_instantiations(program);
    let mut struct_types = extract_struct_types(program, &instantiations);
    let enum_types = extract_enum_types(program);
    let enum_payloads = extract_enum_payloads(program, &instantiations);
    let method_map = extract_method_map(program);
    let function_signatures = extract_function_signatures(program);
    let struct_parents = extract_struct_parents(program);
    let skill_methods = extract_skill_method_map(program);
    let trait_methods = extract_trait_methods(program);

    for stmt in &program.statements {
        if let Statement::ExternFunction {
            name,
            params,
            return_type,
            lib_name,
            ..
        } = stmt
        {
            extern_functions.push(MirExternFunction {
                name: canonical_fn_name(name),
                lib_name: lib_name.clone(),
                params: params.iter().map(|(_, t)| t.clone()).collect(),
                return_type: return_type.clone(),
            });
        }
        if let Statement::ExternLib { name, path, .. } = stmt {
            let clean = name.rsplit('.').next().unwrap_or(name);
            extern_libs.push((clean.to_string(), path.clone()));
        }
    }

    // Predeclare runtime externs for built-in functions (bare contains etc.)
    let builtin_runtime_externs: Vec<MirExternFunction> = vec![
        MirExternFunction {
            name: "strcmp".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Str, DataType::Str],
            return_type: DataType::I32,
        },
        MirExternFunction {
            name: "rt_strings_contains".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Str, DataType::Str],
            return_type: DataType::Bool,
        },
        MirExternFunction {
            name: "rt_lists_contains_i64".to_string(),
            lib_name: "c".to_string(),
            params: vec![
                DataType::Vector {
                    element_type: Box::new(DataType::I64),
                    dynamic: true,
                },
                DataType::I64,
            ],
            return_type: DataType::Bool,
        },
        // Runtime functions emitted directly by the `lists::map/filter/fold`
        // HOF lowering (expr_collections.rs). They are never declared through
        // a loaded lib, so without these entries the emitted IR calls them
        // without a `declare` and clang fails with "use of undefined value".
        MirExternFunction {
            name: "rt_list_create".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::I64, DataType::I64],
            return_type: DataType::Unknown,
        },
        MirExternFunction {
            name: "rt_list_len".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Unknown],
            return_type: DataType::I64,
        },
        MirExternFunction {
            name: "rt_list_push_i64".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Unknown, DataType::I64],
            return_type: DataType::Unknown,
        },
        MirExternFunction {
            name: "rt_list_push_ptr".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Unknown, DataType::Unknown],
            return_type: DataType::Unknown,
        },
        MirExternFunction {
            name: "rt_list_push_scalar".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Unknown, DataType::I64, DataType::I64],
            return_type: DataType::Unknown,
        },
        MirExternFunction {
            name: "rt_lists_get_i64".to_string(),
            lib_name: "c".to_string(),
            params: vec![DataType::Unknown, DataType::I64],
            return_type: DataType::I64,
        },
    ];
    for ext in builtin_runtime_externs {
        if !extern_functions.iter().any(|e| e.name == ext.name) {
            extern_functions.push(ext);
        }
    }

    for stmt in &program.statements {
        if let Statement::Function { name, .. } = stmt {
            seen_functions.insert(canonical_fn_name(name));
        }
        if let Statement::Impl {
            type_name, methods, ..
        } = stmt
        {
            for method in methods {
                if let Statement::Function { name, .. } = method {
                    seen_functions.insert(format!(
                        "{}.{}",
                        canonical_fn_name(type_name),
                        canonical_fn_name(name)
                    ));
                }
            }
        }
    }

    let bare_to_qualified = extract_bare_name_map(program, &seen_functions);
    let function_names: HashSet<String> = seen_functions.clone();
    let extern_fn_names: HashSet<String> = extern_functions
        .iter()
        .map(|ext| canonical_fn_name(&ext.name))
        .collect();

    // Collect module-level `set`/`let` bindings. These are lowered as true
    // globals so they are visible from *every* function (not only `main`),
    // matching the legacy backend's cross-function `self.vars` map. The MIR
    // path previously dropped them, producing link errors for scalars and
    // *silent* wrong output (e.g. `0,0`) for struct literals.
    let mut globals: HashMap<String, DataType> = HashMap::new();
    let mut top_level_binding_stmts: Vec<Statement> = Vec::new();
    for stmt in &program.statements {
        match stmt {
            Statement::Let { name, .. } => {
                if let Some(ty) = top_level_global_type(stmt)
                    && is_global_compatible(&ty)
                {
                    globals.insert(name.clone(), ty);
                }
                top_level_binding_stmts.push(stmt.clone());
            }
            Statement::Assignment {
                target: AssignmentTarget::Variable(name),
                ..
            } => {
                if let Some(ty) = top_level_global_type(stmt)
                    && is_global_compatible(&ty)
                {
                    globals.entry(name.clone()).or_insert(ty);
                }
                top_level_binding_stmts.push(stmt.clone());
            }
            _ => {}
        }
    }

    seen_functions.clear();

    // One closure counter for the whole module, not one per function.
    //
    // Closure function names and closure environment struct names are both
    // derived from it, and every function's lowering started at zero. Two
    // functions in the same module therefore both produced `closure_0` and
    // `closure_env_0`, which fails in whichever way the shapes happen to
    // differ: llc rejects the module with "invalid redefinition of function",
    // or the second definition quietly replaces the first's env struct and
    // the surviving one has no fields, so the capture GEP is emitted against
    // `{ }` and llc reports "invalid getelementptr indices".
    let mut next_closure_id = 0usize;

    // The arguments of every extern the program declares: a callback among
    // them is written as a trampoline rather than as a closure.
    let extern_signatures: HashMap<String, Vec<DataType>> = extern_functions
        .iter()
        .map(|ext| (ext.name.clone(), ext.params.clone()))
        .collect();
    // One counter for the whole module, so that two trampolines never share
    // a symbol.
    let mut next_c_trampoline_id = 0usize;
    let mut c_trampolines: Vec<MirCTrampoline> = Vec::new();

    for stmt in &program.statements {
        match stmt {
            Statement::Function {
                name,
                params,
                return_type,
                body,
                ..
            } => {
                if !seen_functions.insert(canonical_fn_name(name)) {
                    continue;
                }
                let mir_params = params
                    .iter()
                    .map(|(pname, ptype)| MirParam {
                        name: pname.clone(),
                        data_type: ptype.clone(),
                    })
                    .collect();

                let mut lower = MirLower {
                    func: MirFunction::new(
                        canonical_fn_name(name),
                        mir_params,
                        return_type.clone(),
                    ),
                    next_temp: 0,
                    vars: HashMap::new(),
                    var_types: HashMap::new(),
                    runtime_tier,
                    panic_strategy,
                    globals: globals.clone(),
                    struct_types: struct_types.clone(),
                    enum_types: enum_types.clone(),
                    enum_payloads: enum_payloads.clone(),
                    bare_to_qualified: bare_to_qualified.clone(),
                    function_names: function_names.clone(),
                    extern_fn_names: extern_fn_names.clone(),
                    extern_signatures: extern_signatures.clone(),
                            function_signatures: function_signatures.clone(),
                    method_map: method_map.clone(),
                    struct_parents: struct_parents.clone(),
                    current_impl_type: None,
                    current_impl_trait: None,
                    skill_methods: skill_methods.clone(),
                    trait_methods: trait_methods.clone(),
                    current_block: 0,
                    loop_stack: Vec::new(),
                    closure_functions: Vec::new(),
                    closure_counter: next_closure_id,
                    c_trampolines: Vec::new(),
                    c_trampoline_counter: next_c_trampoline_id,
                    filename: filename.to_string(),
                    scope_stack: Vec::new(),
                    moved_slots: HashSet::new(),
                    kept_slots: HashSet::new(),
                    borrowed_param_slots: HashSet::new(),
                    unwind_scopes: Vec::new(),
                    next_unwind_scope: 0,
                    catch_depth: 0,
                };

                let body_with_top_level = if name == "main" && !top_level_binding_stmts.is_empty() {
                    let mut combined: Vec<Statement> = top_level_binding_stmts.clone();
                    combined.extend(body.iter().cloned());
                    combined
                } else {
                    body.clone()
                };
                lower.lower_function_body(&body_with_top_level);
                next_closure_id = next_closure_id.max(lower.closure_counter);
                next_c_trampoline_id = next_c_trampoline_id.max(lower.c_trampoline_counter);
                c_trampolines.extend(lower.c_trampolines.drain(..));
                struct_types.extend(lower.struct_types.clone());
                functions.extend(lower.closure_functions);
                if !lower.func.blocks.is_empty() {
                    lower.func.blocks[0].label = "entry".to_string();
                }
                // The scopes that own values, with what each one owns: the
                // backend writes the release of every one of them.
                lower.func.unwind_scopes = lower.unwind_scopes.clone();
                lower.func.body_hash = lower.func.compute_hash();
                functions.push(lower.func);

                if name == "main" {
                    entry_point = Some(name.clone());
                }
            }
            Statement::Impl {
                trait_name, type_name, methods, ..
            } => {
                for method in methods {
                    if let Statement::Function {
                        name,
                        params,
                        return_type,
                        body,
                        ..
                    } = method
                    {
                        let full_name = format!(
                            "{}.{}",
                            canonical_fn_name(type_name),
                            canonical_fn_name(name)
                        );
                        if !seen_functions.insert(full_name.clone()) {
                            continue;
                        }
                        let mir_params: Vec<MirParam> = params
                            .iter()
                            .map(|(pname, ptype)| {
                                // The receiver of a method is the object the
                                // method is called on. `self mut` only says
                                // that the method may write to it: the
                                // receiver is a pointer to the object either
                                // way, so the marker does not reach the code.
                                let dt = if pname == "self"
                                    && (ptype == &DataType::Unknown
                                        || matches!(
                                            ptype,
                                            DataType::RefMut { inner }
                                                if matches!(inner.as_ref(), DataType::Unknown)
                                        ))
                                {
                                    DataType::StructNamed(type_name.clone())
                                } else {
                                    ptype.clone()
                                };
                                MirParam {
                                    name: pname.clone(),
                                    data_type: dt,
                                }
                            })
                            .collect();

                        let mut lower = MirLower {
                            func: MirFunction::new(full_name, mir_params, return_type.clone()),
                            next_temp: 0,
                            vars: HashMap::new(),
                            var_types: HashMap::new(),
                            runtime_tier,
                            panic_strategy,
                            globals: globals.clone(),
                            struct_types: struct_types.clone(),
                            enum_types: enum_types.clone(),
                            enum_payloads: enum_payloads.clone(),
                            bare_to_qualified: bare_to_qualified.clone(),
                            function_names: function_names.clone(),
                            extern_fn_names: extern_fn_names.clone(),
                        extern_signatures: extern_signatures.clone(),
                        function_signatures: function_signatures.clone(),
                            method_map: method_map.clone(),
                            struct_parents: struct_parents.clone(),
                            current_impl_type: Some(type_name.clone()),
                            current_impl_trait: trait_name.clone(),
                            skill_methods: skill_methods.clone(),
                            trait_methods: trait_methods.clone(),
                            current_block: 0,
                            loop_stack: Vec::new(),
                            closure_functions: Vec::new(),
                            scope_stack: Vec::new(),
                            closure_counter: next_closure_id,
                            c_trampolines: Vec::new(),
                            c_trampoline_counter: next_c_trampoline_id,
                            filename: filename.to_string(),
                            moved_slots: HashSet::new(),
                    kept_slots: HashSet::new(),
                            borrowed_param_slots: HashSet::new(),
                            unwind_scopes: Vec::new(),
                            next_unwind_scope: 0,
                            catch_depth: 0,
                        };

                        lower.lower_function_body(body);
                        next_closure_id = next_closure_id.max(lower.closure_counter);
                        next_c_trampoline_id =
                            next_c_trampoline_id.max(lower.c_trampoline_counter);
                        c_trampolines.extend(lower.c_trampolines.drain(..));
                        struct_types.extend(lower.struct_types.clone());
                        functions.extend(lower.closure_functions);
                        if !lower.func.blocks.is_empty() {
                            lower.func.blocks[0].label = "entry".to_string();
                        }
                        lower.func.unwind_scopes = lower.unwind_scopes.clone();
                        lower.func.body_hash = lower.func.compute_hash();
                        functions.push(lower.func);
                    }
                }
            }
            _ => {}
        }
    }

    let mut mp = MirProgram::new(functions, entry_point);
    mp.extern_functions = extern_functions;
    mp.extern_libs = extern_libs;
    mp.struct_types = struct_types;
    mp.c_trampolines = c_trampolines;
    mp.globals = globals;
    mp
}

impl MirLower {
    /// The symbol of a method of a type.
    ///
    /// A type that extends another inherits the methods of the parent: the
    /// method the child does not replace is the one of the parent.
    pub(crate) fn resolve_method_symbol(&self, type_name: &str, method: &str) -> Option<String> {
        let (base, _) = crate::types::generics::split_nominal(type_name);
        if let Some(symbol) = self.method_map.get(&base).and_then(|m| m.get(method)) {
            return Some(symbol.clone());
        }
        let mut current = base.to_string();
        let mut seen = HashSet::new();
        while let Some(parent) = self.struct_parents.get(&current) {
            if !seen.insert(current.clone()) {
                break;
            }
            if let Some(symbol) = self.method_map.get(parent).and_then(|m| m.get(method)) {
                return Some(symbol.clone());
            }
            current = parent.clone();
        }
        None
    }

    /// The symbol of the method that `super.method()` reaches.
    ///
    /// In an implementation of a type the parent is the type the child
    /// extends, and the method is the one of the parent. In an implementation
    /// of a skill the parent is the skill, and its method is implemented in
    /// the same block: the implementation of the child has to answer it too.
    pub(crate) fn resolve_super_method_symbol(&self, method: &str) -> Option<String> {
        let type_name = self.current_impl_type.as_ref()?;
        let (base, _) = crate::types::generics::split_nominal(type_name);
        if self.current_impl_trait.is_some() {
            return self.method_map.get(&base).and_then(|m| m.get(method)).cloned();
        }
        let mut current = base.to_string();
        let mut seen = HashSet::new();
        while let Some(parent) = self.struct_parents.get(&current) {
            if !seen.insert(current.clone()) {
                break;
            }
            if let Some(symbol) = self.method_map.get(parent).and_then(|m| m.get(method)) {
                return Some(symbol.clone());
            }
            current = parent.clone();
        }
        None
    }

    /// Resolve a call target written by the consumer to the name the loader
    /// actually emitted.
    ///
    /// The renamer gives every nested module its own *local* prefix rather than
    /// composing ancestor prefixes (`crypto::hash::sha256::hash` is emitted as
    /// `sha256.hash`, not `crypto.hash.sha256.hash`). A consumer still spells
    /// the call fully qualified, so an exact lookup fails. Falling back to a
    /// whole-segment suffix match against the emitted function names recovers
    /// the target without changing the emitted ABI.
    pub(crate) fn resolve_call_name(&self, name: &str) -> String {
        if let Some(q) = self.bare_to_qualified.get(name) {
            // An extern declaration is an exact name, and it wins over the
            // bare name map: the call `poll(...)` inside the module that
            // declares `extern fn poll` is a call to the C library, not to
            // the module function `proc.poll` that happens to share the
            // name.
            if self.extern_fn_names.contains(name) {
                return name.to_string();
            }
            return q.clone();
        }
        if self.function_names.contains(name) {
            return name.to_string();
        }
        let canonical = crate::canonical_fn_name(name);
        if self.function_names.contains(&canonical) {
            return canonical;
        }
        let mut best: Option<&String> = None;
        for candidate in &self.function_names {
            if canonical.ends_with(&format!(".{candidate}")) {
                if best.is_none_or(|b| candidate.len() > b.len()) {
                    best = Some(candidate);
                }
            }
        }
        match best {
            Some(b) => b.clone(),
            None => name.to_string(),
        }
    }

    /// Resolve a *reference* to a function to the name the loader emitted.
    ///
    /// The lookup mirrors [`Self::resolve_call_name`], but it only answers for
    /// a function the program defines: an extern declaration has no code
    /// pointer of its own and no environment, so it cannot be carried by a
    /// function value.
    pub(crate) fn resolve_function_ref_name(&self, name: &str) -> Option<String> {
        if let Some(q) = self.bare_to_qualified.get(name) {
            if self.extern_fn_names.contains(name) {
                return None;
            }
            return Some(q.clone());
        }
        if self.extern_fn_names.contains(name) {
            return None;
        }
        if self.function_names.contains(name) {
            return Some(name.to_string());
        }
        let canonical = crate::canonical_fn_name(name);
        if self.function_names.contains(&canonical) {
            return Some(canonical);
        }
        let mut best: Option<&String> = None;
        for candidate in &self.function_names {
            if canonical.ends_with(&format!(".{candidate}")) {
                if best.is_none_or(|b| candidate.len() > b.len()) {
                    best = Some(candidate);
                }
            }
        }
        best.cloned()
    }

    pub(crate) fn new_temp(&mut self) -> usize {
        let id = self.next_temp;
        self.next_temp += 1;
        id
    }

    pub(crate) fn new_block(&mut self, label: &str) -> usize {
        let id = self.func.blocks.len();
        self.func.push_block(format!("{}_{}", label, id));
        id
    }

    pub(crate) fn entry_block_id(&mut self) -> usize {
        if self.func.blocks.is_empty() {
            self.func.push_block("entry".to_string());
        }
        0
    }
}
