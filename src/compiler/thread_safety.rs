//! The safety pass for the threads of a program.
//!
//! A thread is a thread of the machine, and the machine knows nothing about
//! the stack of the function that started it. The body of a thread runs with
//! a stack of its own, and the frame of the function that started the thread
//! may be gone by the time the body reads anything it kept.
//!
//! So a body that keeps a reference into a stack frame, or a raw pointer of
//! any kind, is refused. The way to share a value between threads is a cell
//! (`atomic[T]`): the cell lives on the heap and has a lock of its own, so a
//! read of it and a write of it cannot happen at the same time as another
//! thread's read or write.
//!
//! The check is a fixed point over the closures of the program. A closure
//! that keeps a stack borrow is not unsafe by itself: it is unsafe when
//! something that outlives it holds it. The graph of the closures — which
//! closure captures which — says that, and the point of the fixed point is
//! that the answer does not depend on the order the closures are visited in.
//!
//! The frames are what make the answer precise. Every function body and
//! every closure body is a frame, and the frame of the body of a thread is
//! the one the thread owns. A closure that borrows a frame inside that one
//! is safe: the borrow dies with the thread. A closure that borrows a frame
//! outside it is not: the frame belongs to a function that may return while
//! the thread is still running.

use std::collections::{HashMap, HashSet};

use crate::canonical_fn_name;
use crate::error::Span;
use crate::error::diagnostic::DiagnosticCode;
use crate::error::{MireError, Result};
use crate::parser::ast::{
    AssignmentTarget, CaptureMode, DataType, Expression, Identifier, Program, Statement,
};

/// The frame of a place the compiler cannot name.
///
/// A reference the program captured by value points at something the
/// compiler does not know: the program made the reference, and the compiler
/// only knows that it is a reference. Such a capture is treated as a borrow
/// of a frame that is not there, so it is never inside the frame of a
/// thread.
const UNKNOWN_FRAME: usize = usize::MAX;

/// Where a binding lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Home {
    /// A global of the program. It lives for as long as the program does,
    /// and it is not on any stack.
    Global,
    /// A local of the frame with this id.
    Frame(usize),
}

/// What a name holds, when the pass can follow it.
#[derive(Debug, Clone)]
enum Binding {
    /// The name holds a closure written in the program.
    Closure(usize),
    /// The name holds a named function.
    Function(String),
    /// The name holds something the pass cannot follow.
    Opaque,
}

/// A name in scope, with what it holds and where it lives.
#[derive(Debug, Clone)]
struct ScopeEntry {
    name: String,
    binding: Binding,
    home: Home,
}

/// One closure of the program, with what it keeps.
struct Closure {
    /// The frame of the body of the closure.
    frame: usize,
    /// The frames the closure keeps a pointer into by itself.
    direct_frames: Vec<usize>,
    /// The closure keeps a raw pointer by itself.
    direct_raw_pointer: bool,
    /// The closures the closure captures, by value.
    captured: Vec<usize>,
    /// The closures written inside the body of the closure.
    nested: Vec<usize>,
}

/// What a closure keeps, once the closures it captures have been folded in.
#[derive(Debug, Clone, Default)]
struct Summary {
    /// The frames the environment of the closure points into.
    frames: HashSet<usize>,
    /// The closure keeps a raw pointer.
    raw_pointer: bool,
}

/// The body of a thread.
#[derive(Debug, Clone)]
enum Body {
    /// The body is a closure of the program.
    Closure(usize),
    /// The body is something the pass cannot follow.
    Unknown,
}

/// A `thread::spawn` call of the program.
struct Spawn {
    body: Body,
    span: Span,
}

/// The pass itself.
struct Pass {
    /// The closures of the program.
    closures: Vec<Closure>,
    /// The parent of every frame. The frame of the program itself has no
    /// parent: it is the frame of the globals.
    frames: Vec<Option<usize>>,
    /// The frame the walk is in.
    current_frame: usize,
    /// The scopes of the walk: the names in scope, innermost last.
    scopes: Vec<Vec<ScopeEntry>>,
    /// The closures the walk is inside of, outermost first.
    parents: Vec<usize>,
    /// The named functions of the program, by canonical name.
    functions: HashMap<String, usize>,
    /// The `thread::spawn` calls of the program.
    spawns: Vec<Spawn>,
}

/// Check the threads of a program.
///
/// The pass runs after the type checker, so the captures of every closure
/// are known, and after the borrow checker, so the borrows of the program
/// are already sound on their own.
pub fn check_program(program: &Program) -> Result<()> {
    check_program_partial(program, None)
}

/// Check the threads of the statements the selection keeps.
///
/// The selection is the one the incremental build uses: a statement that is
/// not selected is not walked, so a thread in it is not checked again.
pub fn check_program_partial(program: &Program, selection: Option<&[bool]>) -> Result<()> {
    let mut pass = Pass::new(program);
    pass.collect_functions(program);
    pass.walk_program(program, selection);
    let summaries = pass.summaries();
    pass.check_spawns(&summaries)
}

impl Pass {
    fn new(_program: &Program) -> Self {
        // The frame of the program: the globals live there, and they are not
        // on any stack.
        Self {
            closures: Vec::new(),
            frames: vec![None],
            current_frame: 0,
            scopes: vec![Vec::new()],
            parents: Vec::new(),
            functions: HashMap::new(),
            spawns: Vec::new(),
        }
    }

    /// Collect the named functions of the program.
    ///
    /// The collection is a walk of its own because a thread may name a
    /// function the program declares further down: the body of the thread
    /// has to be found whatever the order of the declarations is.
    fn collect_functions(&mut self, program: &Program) {
        for statement in &program.statements {
            match statement {
                Statement::Function {
                    name,
                    body: _,
                    ..
                } => {
                    let canonical = canonical_fn_name(name);
                    let node = self.new_closure(true);
                    self.functions.insert(canonical.clone(), node);
                }
                Statement::Impl {
                    type_name, methods, ..
                } => {
                    for method in methods {
                        if let Statement::Function {
                            name, body: _, ..
                        } = method
                        {                            let canonical = format!(
                                "{}.{}",
                                canonical_fn_name(type_name),
                                canonical_fn_name(name)
                            );
                            let node = self.new_closure(true);
                            self.functions.insert(canonical, node);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn new_closure(&mut self, _is_function: bool) -> usize {
        let id = self.closures.len();
        self.closures.push(Closure {
            frame: self.current_frame,
            direct_frames: Vec::new(),
            direct_raw_pointer: false,
            captured: Vec::new(),
            nested: Vec::new(),
        });
        id
    }

    // ── The walk ──────────────────────────────────────────────────────────

    fn walk_program(&mut self, program: &Program, selection: Option<&[bool]>) {
        for (index, statement) in program.statements.iter().enumerate() {
            if let Some(mask) = selection
                && !mask.get(index).copied().unwrap_or(true)
            {
                continue;
            }
            self.walk_statement(statement);
        }
    }

    fn walk_statements(&mut self, statements: &[Statement]) {
        for statement in statements {
            self.walk_statement(statement);
        }
    }

    fn walk_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Let { name, value, .. } => {
                if let Some(value) = value {
                    let binding = self.walk_expression(value);
                    self.bind(name, binding, self.home());
                }
            }
            Statement::LetTuple { names, value, .. } => {
                self.walk_expression(value);
                for name in names {
                    self.bind(name, Binding::Opaque, self.home());
                }
            }
            Statement::Assignment { target, value, .. } => {
                let binding = self.walk_expression(value);
                if let AssignmentTarget::Variable(name) = target {
                    self.bind(name, binding, self.home());
                }
            }
            Statement::Function {
                name, params, body, ..
            } => {
                let canonical = canonical_fn_name(name);
                let node = match self.functions.get(&canonical) {
                    Some(node) => *node,
                    None => {
                        let node = self.new_closure(true);
                        self.functions.insert(canonical.clone(), node);
                        node
                    }
                };
                self.bind(name, Binding::Function(canonical), Home::Global);
                self.walk_function_body(node, params, body);
            }
            Statement::Return(value) => {
                if let Some(value) = value {
                    self.walk_expression(value);
                }
            }
            Statement::Expression(expression) => {
                self.walk_expression(expression);
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk_expression(condition);
                self.scopes.push(Vec::new());
                self.walk_statements(then_branch);
                self.scopes.pop();
                if let Some(branch) = else_branch {
                    self.scopes.push(Vec::new());
                    self.walk_statements(branch);
                    self.scopes.pop();
                }
            }
            Statement::While { condition, body } => {
                self.walk_expression(condition);
                self.scopes.push(Vec::new());
                self.walk_statements(body);
                self.scopes.pop();
            }
            Statement::For {
                variable,
                index,
                iterable,
                body,
            } => {
                self.walk_expression(iterable);
                self.scopes.push(Vec::new());
                self.bind(variable, Binding::Opaque, self.home());
                if let Some(index) = index {
                    self.bind(index, Binding::Opaque, self.home());
                }
                self.walk_statements(body);
                self.scopes.pop();
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                self.walk_expression(value);
                for (pattern, body) in cases {
                    self.scopes.push(Vec::new());
                    self.walk_expression(pattern);
                    self.walk_statements(body);
                    self.scopes.pop();
                }
                self.scopes.push(Vec::new());
                self.walk_statements(default);
                self.scopes.pop();
            }
            Statement::Find {
                variable,
                iterable,
                body,
            } => {
                self.walk_expression(iterable);
                self.scopes.push(Vec::new());
                self.bind(variable, Binding::Opaque, self.home());
                self.walk_statements(body);
                self.scopes.pop();
            }
            Statement::Drop { value } => {
                self.walk_expression(value);
            }
            Statement::New { value, .. } => {
                if let Some(value) = value {
                    self.walk_expression(value);
                }
            }
            Statement::Own { value, .. } => {
                if let Some(value) = value {
                    self.walk_expression(value);
                }
            }
            Statement::Move { value, .. } => {
                self.walk_expression(value);
            }
            Statement::Unsafe { body, .. } => {
                self.scopes.push(Vec::new());
                self.walk_statements(body);
                self.scopes.pop();
            }
            Statement::Asm { instructions } => {
                for (_, expression) in instructions {
                    self.walk_expression(expression);
                }
            }
            Statement::Type { fields, .. } => {
                self.scopes.push(Vec::new());
                self.walk_statements(fields);
                self.scopes.pop();
            }
            Statement::Impl {
                type_name, methods, ..
            } => {
                for method in methods {
                    if let Statement::Function {
                        name,
                        params,
                        body,
                        ..
                    } = method
                    {
                        let canonical = format!(
                            "{}.{}",
                            canonical_fn_name(type_name),
                            canonical_fn_name(name)
                        );
                        let node = match self.functions.get(&canonical) {
                            Some(node) => *node,
                            None => {
                                let node = self.new_closure(true);
                                self.functions.insert(canonical, node);
                                node
                            }
                        };
                        self.walk_function_body(node, params, body);
                    }
                }
            }
            _ => {}
        }
    }

    /// Walk the body of a named function.
    ///
    /// The body is a frame of its own: the locals of the function live
    /// there, and a closure written inside it borrows that frame.
    fn walk_function_body(
        &mut self,
        node: usize,
        params: &[(String, DataType)],
        body: &[Statement],
    ) {
        let frame = self.push_frame();
        self.closures[node].frame = frame;
        self.scopes.push(Vec::new());
        for (param, _) in params {
            self.bind(param, Binding::Opaque, Home::Frame(frame));
        }
        self.parents.push(node);
        self.walk_statements(body);
        self.parents.pop();
        self.scopes.pop();
        self.pop_frame();
    }

    fn walk_expression(&mut self, expression: &Expression) -> Binding {
        // A raw pointer in the body of a closure is an address the compiler
        // cannot check, and the thread that runs the body is not the thread
        // that wrote it.
        if let Some(&current) = self.parents.last()
            && is_raw_pointer(&expression.data_type())
        {
            self.closures[current].direct_raw_pointer = true;
        }
        match expression {
            Expression::Literal { .. } => Binding::Opaque,
            Expression::Identifier(ident) => self.lookup_binding(&ident.name),
            Expression::BinaryOp { left, right, .. } => {
                self.walk_expression(left);
                self.walk_expression(right);
                Binding::Opaque
            }
            Expression::UnaryOp { operand, .. } => {
                self.walk_expression(operand);
                Binding::Opaque
            }
            Expression::NamedArg { value, .. } => {
                self.walk_expression(value);
                Binding::Opaque
            }
            Expression::Call {
                name,
                args,
                name_line,
                name_column,
                ..
            } => {
                let mut bindings = Vec::with_capacity(args.len());
                for argument in args {
                    bindings.push(self.walk_expression(argument));
                }
                if name == "thread.spawn" && !args.is_empty() {
                    let body = self.resolve_thread_body(&args[0], bindings.first());
                    self.spawns.push(Spawn {
                        body,
                        span: Span::new(*name_line, *name_column),
                    });
                }
                Binding::Opaque
            }
            Expression::List { elements, .. } => {
                for element in elements {
                    self.walk_expression(element);
                }
                Binding::Opaque
            }
            Expression::Dict { entries, .. } => {
                for (key, value) in entries {
                    self.walk_expression(key);
                    self.walk_expression(value);
                }
                Binding::Opaque
            }
            Expression::Tuple { elements, .. } => {
                for element in elements {
                    self.walk_expression(element);
                }
                Binding::Opaque
            }
            Expression::Index { target, index, .. } => {
                self.walk_expression(target);
                self.walk_expression(index);
                Binding::Opaque
            }
            Expression::MemberAccess { target, .. } => {
                self.walk_expression(target);
                self.member_binding(expression)
            }
            Expression::Closure {
                params,
                body,
                capture,
                capture_modes,
                ..
            } => self.walk_closure(params, body, capture, capture_modes),
            Expression::Reference { expr, .. } => {
                self.walk_expression(expr);
                Binding::Opaque
            }
            Expression::Dereference { expr, .. } => {
                self.walk_expression(expr);
                Binding::Opaque
            }
            Expression::Box { value, .. } => {
                self.walk_expression(value);
                Binding::Opaque
            }
            Expression::Pipeline { input, stage, .. } => {
                self.walk_expression(input);
                self.walk_expression(stage);
                Binding::Opaque
            }
            Expression::Try { expr, .. } => {
                self.walk_expression(expr);
                Binding::Opaque
            }
            Expression::Ok { value, .. } | Expression::Err { value, .. } => {
                self.walk_expression(value);
                Binding::Opaque
            }
            Expression::Some { value, .. } => {
                self.walk_expression(value);
                Binding::Opaque
            }
            Expression::Match {
                value,
                cases,
                default,
                ..
            } => {
                self.walk_expression(value);
                for (pattern, result) in cases {
                    self.scopes.push(Vec::new());
                    self.walk_expression(pattern);
                    self.walk_expression(result);
                    self.scopes.pop();
                }
                self.walk_expression(default);
                Binding::Opaque
            }
            Expression::EnumVariant { payloads, .. } => {
                for payload in payloads {
                    self.walk_expression(payload);
                }
                Binding::Opaque
            }
            Expression::Ascription { expr, .. } => {
                self.walk_expression(expr);
                Binding::Opaque
            }
            Expression::Catch { body, .. } => {
                self.scopes.push(Vec::new());
                self.walk_statements(body);
                self.scopes.pop();
                Binding::Opaque
            }
            Expression::UseMacro { inner } | Expression::MacroCall { inner } => {
                self.walk_expression(inner);
                Binding::Opaque
            }
            Expression::EnumVariantPath { .. } => Binding::Opaque,
        }
    }

    /// Walk a closure written in an expression.
    ///
    /// The closure keeps two things: what it captured, and what its body
    /// uses. The captures are resolved in the scope the closure is written
    /// in, and the body is a frame of its own.
    fn walk_closure(
        &mut self,
        params: &[(String, DataType)],
        body: &[Statement],
        capture: &[(String, DataType)],
        capture_modes: &[(String, CaptureMode)],
    ) -> Binding {
        let node = self.new_closure(false);
        if let Some(&parent) = self.parents.last() {
            self.closures[parent].nested.push(node);
        }

        let mut direct_frames = Vec::new();
        let mut raw_pointer = false;
        let mut captured = Vec::new();
        for (name, data_type) in capture {
            let mode = capture_modes
                .iter()
                .find(|(captured_name, _)| captured_name == name)
                .map(|(_, mode)| *mode)
                .unwrap_or(CaptureMode::Move);
            let entry = self.lookup_entry(name);
            match mode {
                CaptureMode::Ref | CaptureMode::RefMut => {
                    // The environment holds the address of the binding
                    // itself, so the closure borrows the frame the binding
                    // lives in.
                    match entry.map(|entry| entry.home) {
                        Some(Home::Frame(frame)) => direct_frames.push(frame),
                        Some(Home::Global) => {}
                        None => direct_frames.push(UNKNOWN_FRAME),
                    }
                }
                CaptureMode::Move => {
                    if is_reference(data_type) {
                        // A reference captured by value points at something
                        // the compiler cannot name.
                        direct_frames.push(UNKNOWN_FRAME);
                    }
                }
            }
            if is_raw_pointer(data_type) {
                raw_pointer = true;
            }
            if let Some(Binding::Closure(other)) = entry.map(|entry| entry.binding.clone()) {
                captured.push(other);
            }
        }
        self.closures[node].direct_frames = direct_frames;
        self.closures[node].direct_raw_pointer = raw_pointer;
        self.closures[node].captured = captured;

        // The body of the closure is a frame of its own. The captures keep
        // the home they had: a capture by reference is the address of the
        // original binding, not a copy of it.
        let frame = self.push_frame();
        self.closures[node].frame = frame;
        self.scopes.push(Vec::new());
        for (name, _) in capture {
            let entry = self.lookup_entry(name);
            let binding = entry
                .map(|entry| entry.binding.clone())
                .unwrap_or(Binding::Opaque);
            let home = entry.map(|entry| entry.home).unwrap_or(Home::Frame(frame));
            self.bind(name, binding, home);
        }
        for (param, _) in params {
            self.bind(param, Binding::Opaque, Home::Frame(frame));
        }
        self.parents.push(node);
        self.walk_statements(body);
        self.parents.pop();
        self.scopes.pop();
        self.pop_frame();

        Binding::Closure(node)
    }

    // ── The scopes ────────────────────────────────────────────────────────

    /// The home of a binding declared here.
    fn home(&self) -> Home {
        if self.current_frame == 0 {
            Home::Global
        } else {
            Home::Frame(self.current_frame)
        }
    }

    fn bind(&mut self, name: &str, binding: Binding, home: Home) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.push(ScopeEntry {
                name: name.to_string(),
                binding,
                home,
            });
        }
    }

    fn lookup_entry(&self, name: &str) -> Option<&ScopeEntry> {
        for scope in self.scopes.iter().rev() {
            for entry in scope.iter().rev() {
                if entry.name == name {
                    return Some(entry);
                }
            }
        }
        None
    }

    fn lookup_binding(&self, name: &str) -> Binding {
        self.lookup_entry(name)
            .map(|entry| entry.binding.clone())
            .unwrap_or(Binding::Opaque)
    }

    // ── The frames ────────────────────────────────────────────────────────

    fn push_frame(&mut self) -> usize {
        let frame = self.frames.len();
        self.frames.push(Some(self.current_frame));
        self.current_frame = frame;
        frame
    }

    /// Leave the frame the walk is in.
    ///
    /// The frame itself stays in the tree: the frames are the answer the
    /// pass gives, and a frame that is gone cannot be looked at later.
    fn pop_frame(&mut self) {
        let parent = self.frames[self.current_frame];
        self.current_frame = parent.unwrap_or(0);
    }

    /// True when `frame` is `root` or sits inside it.
    ///
    /// A frame the compiler cannot name is never inside anything: it is the
    /// frame of a reference that points at a place nobody wrote down.
    fn is_within(&self, frame: usize, root: usize) -> bool {
        if frame == UNKNOWN_FRAME || frame >= self.frames.len() {
            return false;
        }
        let mut current = Some(frame);
        while let Some(id) = current {
            if id == root {
                return true;
            }
            current = self.frames[id];
        }
        false
    }

    // ── The threads ───────────────────────────────────────────────────────

    /// The body of a thread, when the pass can follow it.
    fn resolve_thread_body(&self, expression: &Expression, hint: Option<&Binding>) -> Body {
        match expression {
            Expression::Closure { .. } => match hint {
                Some(Binding::Closure(node)) => Body::Closure(*node),
                _ => Body::Unknown,
            },
            Expression::Identifier(ident) => match self.lookup_binding(&ident.name) {
                Binding::Closure(node) => Body::Closure(node),
                Binding::Function(name) => self.function_body(&name),
                Binding::Opaque => self.function_body(&ident.name),
            },
            Expression::MemberAccess { .. } => {
                let name = self.member_name(expression);
                match name {
                    Some(name) => self.function_body(&name),
                    None => Body::Unknown,
                }
            }
            _ => Body::Unknown,
        }
    }

    /// The binding of a member access, when the member is a function.
    fn member_binding(&self, expression: &Expression) -> Binding {
        let Some(name) = self.member_name(expression) else {
            return Binding::Opaque;
        };
        match self.lookup_function(&name) {
            Some(node) => Binding::Function(self.functions_name(&name, node)),
            None => Binding::Opaque,
        }
    }

    /// The full name of a member access, when its target is a name.
    fn member_name(&self, expression: &Expression) -> Option<String> {
        let Expression::MemberAccess { target, member, .. } = expression else {
            return None;
        };
        match &**target {
            Expression::Identifier(Identifier { name, .. }) => {
                Some(format!("{}.{}", name, member))
            }
            _ => None,
        }
    }

    /// The canonical name a function is known by.
    fn functions_name(&self, requested: &str, node: usize) -> String {
        let canonical = canonical_fn_name(requested);
        for (name, other) in &self.functions {
            if *other == node {
                return name.clone();
            }
        }
        canonical
    }

    /// The node of a named function, when the program declares one.
    fn lookup_function(&self, name: &str) -> Option<usize> {
        let canonical = canonical_fn_name(name);
        if let Some(node) = self.functions.get(&canonical) {
            return Some(*node);
        }
        let mut stripped = canonical;
        while let Some(next) = strip_root_namespace(&stripped) {
            if next == stripped {
                break;
            }
            if let Some(node) = self.functions.get(&next) {
                return Some(*node);
            }
            stripped = next;
        }
        None
    }

    /// The body of a named function, when the pass can follow it.
    fn function_body(&self, name: &str) -> Body {
        match self.lookup_function(name) {
            Some(node) => Body::Closure(node),
            None => Body::Unknown,
        }
    }

    // ── The fixed point ───────────────────────────────────────────────────

    /// What every closure keeps, once the closures it captures are folded
    /// in.
    ///
    /// The fixed point is reached by repetition: a closure keeps what it
    /// keeps by itself and what the closures it captures keep. The answer
    /// does not depend on the order the closures are visited in, which is
    /// what the repetition buys.
    fn summaries(&self) -> Vec<Summary> {
        let mut summaries: Vec<Summary> = self
            .closures
            .iter()
            .map(|closure| Summary {
                frames: closure.direct_frames.iter().copied().collect(),
                raw_pointer: closure.direct_raw_pointer,
            })
            .collect();
        loop {
            let mut changed = false;
            for (index, closure) in self.closures.iter().enumerate() {
                for &other in &closure.captured {
                    let inherited = summaries[other].clone();
                    if summaries[index].raw_pointer || inherited.raw_pointer {
                        if !summaries[index].raw_pointer {
                            summaries[index].raw_pointer = true;
                            changed = true;
                        }
                    }
                    for frame in &inherited.frames {
                        if summaries[index].frames.insert(*frame) {
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        summaries
    }

    /// Check every thread of the program.
    fn check_spawns(&self, summaries: &[Summary]) -> Result<()> {
        for spawn in &self.spawns {
            let Body::Closure(node) = &spawn.body else {
                continue;
            };
            let frame = self.closures[*node].frame;
            // The body of the thread and every closure written inside it
            // run on the stack of the thread.
            let mut pending = vec![*node];
            let mut visited = HashSet::new();
            while let Some(current) = pending.pop() {
                if !visited.insert(current) {
                    continue;
                }
                let summary = &summaries[current];
                if summary.raw_pointer {
                    return Err(thread_error(
                        spawn.span,
                        "the body of a thread may not use a raw pointer",
                    ));
                }
                for borrowed in &summary.frames {
                    if !self.is_within(*borrowed, frame) {
                        return Err(thread_error(
                            spawn.span,
                            "the body of a thread may not borrow the stack of the function \
                             that started it",
                        ));
                    }
                }
                pending.extend(self.closures[current].nested.iter().copied());
            }
        }
        Ok(())
    }
}

/// The error of a thread that may not be started.
fn thread_error(span: Span, message: &str) -> MireError {
    crate::error::type_error_code_at_span(
        span,
        DiagnosticCode::E0013,
        format!(
            "thread::spawn: {}. A thread runs on a stack of its own, so it may not keep a \
             reference into the stack of the function that started it nor a raw pointer; \
             share a value with a cell (`atomic[T]`) instead.",
            message
        ),
    )
}

/// True when the type is a raw pointer.
fn is_raw_pointer(data_type: &DataType) -> bool {
    matches!(data_type, DataType::Pointer(_))
}

/// True when the type is a reference.
fn is_reference(data_type: &DataType) -> bool {
    matches!(data_type, DataType::Ref { .. } | DataType::RefMut { .. })
}

/// The name without its first namespace.
fn strip_root_namespace(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.trim_start_matches("::");
    if let Some((_, rest)) = normalized.split_once('.') {
        return Some(rest.to_string());
    }
    if let Some((_, rest)) = normalized.split_once("::") {
        return Some(rest.to_string());
    }
    Some(normalized.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    /// The program of a source, with the types the checker resolved.
    ///
    /// The pass reads the captures of the closures, and the checker is the
    /// one that resolves them: a closure that captures nothing has no
    /// captures to read.
    fn program_of(source: &str) -> Program {
        let mut program = parse(source).expect("the program parses");
        let _ = crate::compiler::typeck::check_program_types(&mut program, source);
        program
    }

    /// The error of a program that starts a thread, if it may not.
    fn thread_error_of(source: &str) -> Option<MireError> {
        let program = program_of(source);
        check_program(&program).err()
    }

    #[test]
    fn a_thread_that_captures_a_value_is_allowed() {
        let source = "pub fn main: () { set value = 7 \
            set worker = thread::spawn(() => { return value }) \
            set answer = thread::join(worker) }";
        assert!(thread_error_of(source).is_none());
    }

    #[test]
    fn a_thread_that_borrows_the_stack_is_refused() {
        let source = "pub fn main: () { set counter = 0 mut \
            set worker = thread::spawn(() with (&mut counter) => { return counter }) \
            set answer = thread::join(worker) }";
        let error = thread_error_of(source).expect("the thread is refused");
        assert_eq!(
            error.diagnostic().code,
            DiagnosticCode::E0013,
            "the refusal carries the code of a borrow that outlives its owner"
        );
    }

    #[test]
    fn a_thread_that_captures_a_borrowing_closure_is_refused() {
        // The closure the thread captures borrows the stack itself, so the
        // thread keeps the borrow without knowing it.
        let source = "pub fn main: () { set counter = 0 mut \
            set bump = () with (&mut counter) => { return counter } \
            set worker = thread::spawn(() => { return bump() }) \
            set answer = thread::join(worker) }";
        assert!(thread_error_of(source).is_some());
    }

    #[test]
    fn a_thread_that_borrows_its_own_frame_is_allowed() {
        // The borrow is of the frame of the thread itself: it dies with the
        // thread, and the function that started the thread is not involved.
        let source = "pub fn main: () { \
            set worker = thread::spawn(() => { \
                set counter = 0 mut \
                set bump = () with (&mut counter) => { return counter } \
                return bump() }) \
            set answer = thread::join(worker) }";
        assert!(thread_error_of(source).is_none());
    }

    #[test]
    fn a_thread_that_uses_a_raw_pointer_is_refused() {
        let source = "pub fn main: () { \
            set worker = thread::spawn(() => { set address = (42 :ptr) return 1 }) \
            set answer = thread::join(worker) }";
        let error = thread_error_of(source).expect("the thread is refused");
        assert!(error.to_string().contains("raw pointer"));
    }

    #[test]
    fn a_thread_that_is_a_named_function_is_allowed() {
        let source = "fn worker: () :i64 { return 21 } \
            pub fn main: () { \
                set handle = thread::spawn(worker) \
                set answer = thread::join(handle) }";
        assert!(thread_error_of(source).is_none());
    }

    #[test]
    fn a_named_function_that_uses_a_raw_pointer_is_refused() {
        // The body of the thread is the body of the function, so a raw
        // pointer in it is a raw pointer on the thread.
        let source = "fn worker: () :i64 { set address = (42 :ptr) return 1 } \
            pub fn main: () { \
                set handle = thread::spawn(worker) \
                set answer = thread::join(handle) }";
        assert!(thread_error_of(source).is_some());
    }

    #[test]
    fn a_named_function_that_borrows_its_own_frame_is_allowed() {
        let source = "fn worker: () :i64 { \
                set counter = 0 mut \
                set bump = () with (&mut counter) => { return counter } \
                return bump() } \
            pub fn main: () { \
                set handle = thread::spawn(worker) \
                set answer = thread::join(handle) }";
        assert!(thread_error_of(source).is_none());
    }

    #[test]
    fn a_thread_that_shares_a_cell_is_allowed() {
        // The cell lives on the heap and has a lock of its own, so it is
        // the way to share a value with a thread. The thread borrows it, so
        // the check has to look at the capture and not only at the body.
        let source = "pub fn main: () { set cell = (mire::pal::thread::atomic::new::i64(0) :atomic[i64]) \
            set worker = thread::spawn(() with (&cell) => { return 1 }) \
            set answer = thread::join(worker) }";
        assert!(thread_error_of(source).is_none());
    }

    #[test]
    fn a_global_is_not_on_any_stack() {
        // A global lives for as long as the program does, so a thread may
        // borrow it.
        let source = "set counter = 0 mut \
            pub fn main: () { \
                set worker = thread::spawn(() with (&mut counter) => { return counter }) \
                set answer = thread::join(worker) }";
        assert!(thread_error_of(source).is_none());
    }
}
