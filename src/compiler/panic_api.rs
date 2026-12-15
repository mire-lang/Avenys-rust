//! The lint for public APIs that can panic.
//!
//! A public function is a promise to its callers. When the promise includes a
//! panic, the caller has to recover it with `catch` — and a caller that does
//! not know cannot. The lint says so where the promise is written: on the
//! declaration of the public function, with the place that can panic as a
//! second label.
//!
//! The scan is its own pass, not part of the ordinary warning walk. The
//! ordinary walk skips the statements of a loaded library (a warning in a
//! dependency is not the user's business), but the API surface of a library is
//! exactly what this lint is about: the `pub fn` of `kioto` or of `mire` is
//! what every program calls.
//!
//! A panic that comes from the C runtime is not a panic of the Mire code that
//! wraps it. `pub fn result::unwrap::i64` in the runtime bindings calls
//! `rt_result_unwrap_i64`, and the contract of that symbol belongs to the
//! runtime, not to the wrapper. The lint therefore looks at the Mire-level
//! operations — a division, an index, an `unwrap`, an `assert` — and leaves
//! the runtime symbols alone.

use crate::error::Span;
use crate::error::diagnostic::{
    Diagnostic, DiagnosticCode, Label, LabelStyle, Severity, WarningFilter,
};
use crate::parser::ast::{Attribute, DataType, Expression, Literal, Statement, Visibility};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The ways a Mire function can panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicKind {
    /// `a / b` with an integer `b` that can be zero.
    DivisionByZero,
    /// `a % b` with an integer `b` that can be zero.
    RemainderByZero,
    /// `v[i]` with an `i` outside the bounds of the collection.
    IndexOutOfBounds,
    /// `unwrap()` on a `none` or on a failed `result`.
    Unwrap,
    /// `first()` / `last()` on an empty collection.
    FirstOrLast,
    /// An explicit `panic` or `assert`.
    Explicit,
}

impl PanicKind {
    /// What the panic is, in a sentence that fits after "can panic: ".
    pub fn describe(self) -> &'static str {
        match self {
            Self::DivisionByZero => "an integer division by zero",
            Self::RemainderByZero => "an integer remainder by zero",
            Self::IndexOutOfBounds => "an index outside the bounds of a collection",
            Self::Unwrap => "an unwrap of a `none` or of a failed `result`",
            Self::FirstOrLast => "the first or the last element of an empty collection",
            Self::Explicit => "an explicit panic",
        }
    }
}

/// A place where a function can panic.
#[derive(Debug, Clone)]
pub struct PanicSite {
    pub kind: PanicKind,
    pub span: Span,
}

/// The public function of a statement, with the pieces the lint needs.
struct PublicFunction<'a> {
    name: &'a str,
    attributes: &'a [Attribute],
    body: &'a [Statement],
    name_line: usize,
    name_column: usize,
}

/// The attribute that turns the lint off for one function.
const ALLOW_ATTRIBUTE: &str = "panicking_public_api";

/// The name segments that say the panic is part of the contract.
///
/// `result::unwrap::i64` panics on a failed result, and its name says so
/// before the body is read. A function whose name carries one of these words
/// is not hiding anything, and a warning about it is noise.
const PANICKING_NAME_SEGMENTS: [&str; 3] = ["unwrap", "panic", "assert"];

/// Collect the places where the body of a function can panic.
///
/// The scan is about the operations that panic, not about the paths that
/// reach them: a division under a guard that proves the divisor is not zero
/// is still reported, because the guard is not part of the promise the lint
/// reads. The one exception is a divisor that is a literal other than zero —
/// nothing can make it zero.
pub fn collect_panic_sites(body: &[Statement]) -> Vec<PanicSite> {
    let mut sites = Vec::new();
    collect_statement_sites(body, &mut sites);
    sites
}

fn collect_statement_sites(statements: &[Statement], sites: &mut Vec<PanicSite>) {
    for statement in statements {
        match statement {
            Statement::Let {
                value: Some(value), ..
            } => collect_expr_sites(value, sites),
            Statement::Let { value: None, .. } => {}
            Statement::LetTuple { value, .. } => collect_expr_sites(value, sites),
            Statement::Assignment { value, .. } => collect_expr_sites(value, sites),
            Statement::Return(Some(value)) => collect_expr_sites(value, sites),
            Statement::Return(None) => {}
            Statement::Expression(expr) => collect_expr_sites(expr, sites),
            Statement::Drop { value } => collect_expr_sites(value, sites),
            Statement::New {
                value: Some(value), ..
            } => collect_expr_sites(value, sites),
            Statement::Own {
                value: Some(value), ..
            } => collect_expr_sites(value, sites),
            Statement::Move { value, .. } => collect_expr_sites(value, sites),
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_expr_sites(condition, sites);
                collect_statement_sites(then_branch, sites);
                if let Some(else_branch) = else_branch {
                    collect_statement_sites(else_branch, sites);
                }
            }
            Statement::While { condition, body } => {
                collect_expr_sites(condition, sites);
                collect_statement_sites(body, sites);
            }
            Statement::For { iterable, body, .. } => {
                collect_expr_sites(iterable, sites);
                collect_statement_sites(body, sites);
            }
            Statement::Find { iterable, body, .. } => {
                collect_expr_sites(iterable, sites);
                collect_statement_sites(body, sites);
            }
            Statement::Match {
                value,
                cases,
                default,
            } => {
                collect_expr_sites(value, sites);
                for (_, body) in cases {
                    collect_statement_sites(body, sites);
                }
                collect_statement_sites(default, sites);
            }
            Statement::Unsafe { body, .. } => collect_statement_sites(body, sites),
            Statement::Asm { instructions } => {
                for (_, value) in instructions {
                    collect_expr_sites(value, sites);
                }
            }
            // A nested function is a function of its own: it is audited on its
            // own, and its panics are not the caller's.
            Statement::Function { .. } => {}
            _ => {}
        }
    }
}

fn collect_expr_sites(expr: &Expression, sites: &mut Vec<PanicSite>) {
    match expr {
        Expression::Literal { .. } | Expression::Identifier(_) => {}
        Expression::BinaryOp {
            operator,
            left,
            right,
            ..
        } => {
            if let Some(kind) = division_panic_kind(operator, left, right) {
                sites.push(PanicSite {
                    kind,
                    span: crate::compiler::location::expression_location(expr),
                });
            }
            collect_expr_sites(left, sites);
            collect_expr_sites(right, sites);
        }
        Expression::UnaryOp { operand, .. } => collect_expr_sites(operand, sites),
        Expression::NamedArg { value, .. } => collect_expr_sites(value, sites),
        Expression::Call { name, args, .. } => {
            if let Some(kind) = panic_kind_of_call(name) {
                sites.push(PanicSite {
                    kind,
                    span: crate::compiler::location::expression_location(expr),
                });
            }
            for arg in args {
                collect_expr_sites(arg, sites);
            }
        }
        Expression::List { elements, .. } | Expression::Tuple { elements, .. } => {
            for element in elements {
                collect_expr_sites(element, sites);
            }
        }
        Expression::Dict { entries, .. } => {
            for (key, value) in entries {
                collect_expr_sites(key, sites);
                collect_expr_sites(value, sites);
            }
        }
        Expression::Index { target, index, .. } => {
            if is_bounds_checked(target) {
                sites.push(PanicSite {
                    kind: PanicKind::IndexOutOfBounds,
                    span: crate::compiler::location::expression_location(expr),
                });
            }
            collect_expr_sites(target, sites);
            collect_expr_sites(index, sites);
        }
        Expression::MemberAccess { target, .. } => collect_expr_sites(target, sites),
        Expression::Closure { body, .. } => collect_statement_sites(body, sites),
        Expression::Reference { expr, .. }
        | Expression::Dereference { expr, .. }
        | Expression::Box { value: expr, .. }
        | Expression::Pipeline { input: expr, .. }
        | Expression::Try { expr, .. }
        | Expression::Ok { value: expr, .. }
        | Expression::Err { value: expr, .. }
        | Expression::Some { value: expr, .. }
        | Expression::Ascription { expr, .. }
        | Expression::UseMacro { inner: expr }
        | Expression::MacroCall { inner: expr } => collect_expr_sites(expr, sites),
        Expression::Match {
            value,
            cases,
            default,
            ..
        } => {
            collect_expr_sites(value, sites);
            for (pattern, result) in cases {
                collect_expr_sites(pattern, sites);
                collect_expr_sites(result, sites);
            }
            collect_expr_sites(default, sites);
        }
        Expression::EnumVariant { payloads, .. } => {
            for payload in payloads {
                collect_expr_sites(payload, sites);
            }
        }
        Expression::Catch { body, .. } => collect_statement_sites(body, sites),
        Expression::EnumVariantPath { .. } => {}
    }
}

/// The panic an integer division or remainder can raise.
///
/// A float division never panics: it answers `inf` or `nan`. The divisor is
/// the only part that matters, and a literal other than zero is the one
/// divisor that cannot be zero.
fn division_panic_kind(
    operator: &str,
    left: &Expression,
    right: &Expression,
) -> Option<PanicKind> {
    let kind = match operator {
        "/" => PanicKind::DivisionByZero,
        "%" => PanicKind::RemainderByZero,
        _ => return None,
    };
    if is_float(left) || is_float(right) {
        return None;
    }
    if is_nonzero_literal(right) {
        return None;
    }
    Some(kind)
}

fn is_float(expr: &Expression) -> bool {
    matches!(expr.data_type(), DataType::F32 | DataType::F64)
}

fn is_nonzero_literal(expr: &Expression) -> bool {
    match expr {
        Expression::Literal {
            lit: Literal::Int(value),
            ..
        } => *value != 0,
        Expression::Ascription { expr, .. } => is_nonzero_literal(expr),
        _ => false,
    }
}

/// Whether reading `target[index]` checks the bounds and panics when the
/// index is outside the collection.
///
/// A map and a dictionary answer with what they have (or with nothing), and a
/// string is not indexed at all. An array, a vector and a list are.
fn is_bounds_checked(target: &Expression) -> bool {
    let target_type = match target.data_type() {
        DataType::Ref { inner } | DataType::RefMut { inner } => *inner,
        other => other,
    };
    matches!(
        target_type,
        DataType::Array { .. } | DataType::Vector { .. } | DataType::List
    )
}

/// The panic a call can raise.
///
/// The names are the ones the type checker routes a method call to: `unwrap`
/// on a `maybe` becomes `maybe.unwrap.<type>`, `unwrap` on a `result` is
/// `result::unwrap::<type>`, and the first and the last element of a vector
/// are `vec.first.<type>` and `vec.last.<type>`. A module prefix may sit in
/// front of them, so the tail of the name is what counts.
fn panic_kind_of_call(name: &str) -> Option<PanicKind> {
    let segments: Vec<&str> = name.split('.').collect();
    let tail: Vec<&str> = segments
        .iter()
        .rev()
        .take(3)
        .rev()
        .copied()
        .collect();
    match tail.as_slice() {
        // `maybe.unwrap.<type>` — `maybe.unwrap.or.<type>` has four segments
        // and never matches here.
        ["maybe", "unwrap", _] => Some(PanicKind::Unwrap),
        // `result::unwrap::<type>` — `result::unwrap::or::<type>` and
        // `result::unwrap::err::str` have more segments and never match.
        ["result", "unwrap", _] => Some(PanicKind::Unwrap),
        ["arr", "first", _] | ["vec", "first", _] => Some(PanicKind::FirstOrLast),
        ["arr", "last", _] | ["vec", "last", _] => Some(PanicKind::FirstOrLast),
        ["pal", "assert", "fail"] | ["pal", "panic", "loc"] => Some(PanicKind::Explicit),
        _ => None,
    }
}

/// The public functions a statement declares.
fn public_functions(statement: &Statement) -> Vec<PublicFunction<'_>> {
    let mut functions = Vec::new();
    match statement {
        Statement::Function {
            name,
            attributes,
            body,
            visibility,
            name_line,
            name_column,
            ..
        } => {
            if is_public_api(name, attributes, *visibility) {
                functions.push(PublicFunction {
                    name,
                    attributes,
                    body,
                    name_line: *name_line,
                    name_column: *name_column,
                });
            }
        }
        Statement::Impl { methods, .. } => {
            for method in methods {
                if let Statement::Function {
                    name,
                    attributes,
                    body,
                    visibility,
                    name_line,
                    name_column,
                    ..
                } = method
                    && is_public_api(name, attributes, *visibility)
                {
                    functions.push(PublicFunction {
                        name,
                        attributes,
                        body,
                        name_line: *name_line,
                        name_column: *name_column,
                    });
                }
            }
        }
        _ => {}
    }
    functions
}

/// Whether a function is part of the API a caller can reach.
///
/// `main` is the entry point of the program, not an API of it. A macro is a
/// template, not a function a caller can reach. A test is a test. A name that
/// carries the panic in it (`unwrap`, `panic`, `assert`) already says what
/// the function does.
fn is_public_api(name: &str, attributes: &[Attribute], visibility: Visibility) -> bool {
    if visibility != Visibility::Public {
        return false;
    }
    if name == "main" {
        return false;
    }
    if attributes
        .iter()
        .any(|attribute| attribute.name == "macro!" || attribute.name == "test")
    {
        return false;
    }
    !name
        .split(['.', ':'])
        .any(|segment| PANICKING_NAME_SEGMENTS.contains(&segment))
}

/// Whether the function asks for the lint to stay quiet.
fn allows_panic(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.name == "allow"
            && attribute
                .args
                .iter()
                .any(|arg| arg.value == ALLOW_ATTRIBUTE)
    })
}

/// The warning for a public function that can panic.
fn panicking_api_diagnostic(
    function: &PublicFunction<'_>,
    sites: &[PanicSite],
    severity: Severity,
) -> Diagnostic {
    let span = Span::new(function.name_line, function.name_column);
    let first = &sites[0];
    let mut diagnostic = Diagnostic::new(
        severity,
        DiagnosticCode::W0070,
        "Panicking Public API",
        format!(
            "public function '{}' can panic: {}",
            function.name,
            first.kind.describe()
        ),
        span,
    );
    diagnostic.labels.push(Label {
        span,
        length: function.name.len().max(1),
        message: "this function is public".to_string(),
        style: LabelStyle::Primary,
    });
    for site in sites.iter().take(3) {
        diagnostic.labels.push(Label {
            span: site.span,
            length: 1,
            message: site.kind.describe().to_string(),
            style: LabelStyle::Secondary,
        });
    }
    diagnostic.help = Some(
        "return a `maybe` or a `result` instead, or tell the caller that the panic has to be \
         recovered with `catch`"
            .to_string(),
    );
    diagnostic
}

/// Report the public functions of the program that can panic.
///
/// `statement_origins` says which file each statement came from, so a
/// warning on a function of a library points at the library's own file and
/// carries the library's own source text.
pub fn check_panicking_public_apis(
    program: &crate::parser::Program,
    entry_source: &str,
    entry_filename: &str,
    filter: WarningFilter,
    deny: &HashSet<DiagnosticCode>,
    statement_origins: &[PathBuf],
    entry_path: &Path,
    sources: &HashMap<PathBuf, String>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for (index, statement) in program.statements.iter().enumerate() {
        let Some(origin) = statement_origins.get(index) else {
            // A statement the loader did not bring in — a macro injected by
            // the build, the test harness — has no file of its own, and its
            // spans belong to the file it was written in. There is nothing to
            // point at, so there is nothing to say.
            continue;
        };
        let is_entry = origin == entry_path;
        let (source_text, filename) = if is_entry {
            (entry_source.to_string(), entry_filename.to_string())
        } else {
            (
                sources.get(origin).cloned().unwrap_or_default(),
                origin.display().to_string(),
            )
        };

        for function in public_functions(statement) {
            if allows_panic(function.attributes) {
                continue;
            }
            let sites = collect_panic_sites(function.body);
            if sites.is_empty() {
                continue;
            }
            let code = DiagnosticCode::W0070;
            // A denied code is an explicit request, so it is collected even
            // when the filter asks for nothing.
            if !filter.matches(code) && !deny.contains(&code) {
                continue;
            }
            let severity = if deny.contains(&code) {
                Severity::Error
            } else {
                Severity::Warning
            };
            let mut diagnostic = panicking_api_diagnostic(&function, &sites, severity);
            diagnostic.source = Some(source_text.clone());
            diagnostic.filename = Some(filename.clone());
            diagnostics.push(diagnostic);
        }
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::Statement;
    use crate::parser::parse;

    fn program_of(source: &str) -> crate::parser::Program {
        let mut program = parse(source).expect("the program parses");
        // The lint reads the types the checker resolved: the division of two
        // floats does not panic, and that is only known after the check. A
        // program the checker cannot finish (a macro that is not loaded, for
        // instance) still has the names the lint reads.
        let _ = crate::compiler::typeck::check_program_types(&mut program, source);
        program
    }

    fn sites_of(source: &str) -> Vec<PanicKind> {
        let program = program_of(source);
        let mut kinds = Vec::new();
        for statement in &program.statements {
            if let Statement::Function { body, .. } = statement {
                kinds.extend(collect_panic_sites(body).into_iter().map(|site| site.kind));
            }
        }
        kinds
    }

    /// The origins of a program whose statements all come from the entry file.
    fn entry_origins(program: &crate::parser::Program) -> Vec<PathBuf> {
        vec![PathBuf::from("main.mire"); program.statements.len()]
    }

    /// The diagnostics of a program whose statements all come from the entry.
    fn lint_entry(
        source: &str,
        filter: WarningFilter,
        deny: &HashSet<DiagnosticCode>,
    ) -> Vec<Diagnostic> {
        let program = program_of(source);
        let origins = entry_origins(&program);
        check_panicking_public_apis(
            &program,
            source,
            "main.mire",
            filter,
            deny,
            &origins,
            Path::new("main.mire"),
            &HashMap::new(),
        )
    }

    #[test]
    fn an_integer_division_can_panic() {
        let kinds = sites_of("fn divide: (a :i64 b :i64) :i64 { return a / b }");
        assert_eq!(kinds, vec![PanicKind::DivisionByZero]);
    }

    #[test]
    fn a_float_division_never_panics() {
        let kinds = sites_of("fn divide: (a :f64 b :f64) :f64 { return a / b }");
        assert!(kinds.is_empty());
    }

    #[test]
    fn a_literal_divisor_that_is_not_zero_cannot_panic() {
        let kinds = sites_of("fn half: (a :i64) :i64 { return a / 2 }");
        assert!(kinds.is_empty());
    }

    #[test]
    fn a_remainder_can_panic() {
        let kinds = sites_of("fn rest: (a :i64 b :i64) :i64 { return a % b }");
        assert_eq!(kinds, vec![PanicKind::RemainderByZero]);
    }

    #[test]
    fn an_index_out_of_bounds_can_panic() {
        let kinds = sites_of(
            "fn first: (v :vec[i64]) :i64 { return v[0] }",
        );
        assert_eq!(kinds, vec![PanicKind::IndexOutOfBounds]);
    }

    #[test]
    fn a_map_index_never_panics() {
        let kinds = sites_of("fn get: (m :map[str i64]) { set value = m[\"a\"] }");
        assert!(kinds.is_empty());
    }

    #[test]
    fn an_unwrap_can_panic() {
        let kinds = sites_of("fn get: (v :maybe[i64]) :i64 { return v.unwrap() }");
        assert_eq!(kinds, vec![PanicKind::Unwrap]);
    }

    #[test]
    fn an_unwrap_with_a_default_never_panics() {
        let kinds = sites_of("fn get: (v :maybe[i64]) :i64 { return v.unwrap::or(0) }");
        assert!(kinds.is_empty());
    }

    #[test]
    fn the_first_element_of_a_vector_can_panic() {
        let kinds = sites_of("fn first: (v :vec[i64]) :i64 { return v.first() }");
        assert_eq!(kinds, vec![PanicKind::FirstOrLast]);
    }

    #[test]
    fn an_explicit_panic_is_reported() {
        assert_eq!(
            panic_kind_of_call("pal.assert.fail"),
            Some(PanicKind::Explicit)
        );
        assert_eq!(
            panic_kind_of_call("mire.aux.pal.assert.fail"),
            Some(PanicKind::Explicit)
        );
        assert_eq!(
            panic_kind_of_call("pal.panic.loc"),
            Some(PanicKind::Explicit)
        );
    }

    #[test]
    fn a_private_function_is_not_a_public_api() {
        let diagnostics = lint_entry(
            "fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn the_entry_point_is_not_a_public_api() {
        let diagnostics = lint_entry(
            "pub fn main: () { set value = 1 / 0 }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn a_public_function_that_can_panic_is_reported() {
        let diagnostics = lint_entry(
            "pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, DiagnosticCode::W0070);
        assert!(diagnostics[0].message.contains("can panic"));
    }

    #[test]
    fn the_lint_can_be_denied() {
        let diagnostics = lint_entry(
            "pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::from([DiagnosticCode::W0070]),
        );
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, Severity::Error);
    }

    #[test]
    fn the_lint_is_silent_when_the_filter_does_not_ask_for_it() {
        let diagnostics = lint_entry(
            "pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::Off,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn a_denied_code_is_collected_even_when_the_filter_is_off() {
        let diagnostics = lint_entry(
            "pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::Off,
            &HashSet::from([DiagnosticCode::W0070]),
        );
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, Severity::Error);
    }

    #[test]
    fn a_test_is_not_a_public_api() {
        let diagnostics = lint_entry(
            "@[test] pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn a_name_that_carries_the_panic_is_not_reported() {
        let diagnostics = lint_entry(
            "pub fn unwrap::i64: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn the_allow_attribute_turns_the_lint_off() {
        let diagnostics = lint_entry(
            "@[allow(panicking_public_api)] pub fn divide: (a :i64 b :i64) :i64 { return a / b }",
            WarningFilter::All,
            &HashSet::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn a_statement_without_a_file_is_left_alone() {
        let source = "pub fn divide: (a :i64 b :i64) :i64 { return a / b }";
        let program = program_of(source);
        let diagnostics = check_panicking_public_apis(
            &program,
            source,
            "main.mire",
            WarningFilter::All,
            &HashSet::new(),
            &[],
            Path::new("main.mire"),
            &HashMap::new(),
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn a_library_function_is_reported_against_its_own_file() {
        let source = "pub fn divide: (a :i64 b :i64) :i64 { return a / b }";
        let program = program_of(source);
        let library_path = PathBuf::from("/pkg/kioto/modules/math/mod.mr");
        let mut origins = Vec::new();
        origins.push(library_path.clone());
        let mut sources = HashMap::new();
        sources.insert(library_path.clone(), source.to_string());
        let diagnostics = check_panicking_public_apis(
            &program,
            "",
            "main.mire",
            WarningFilter::All,
            &HashSet::new(),
            &origins,
            Path::new("main.mire"),
            &sources,
        );
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].filename.as_deref(),
            Some("/pkg/kioto/modules/math/mod.mr")
        );
        assert_eq!(diagnostics[0].source.as_deref(), Some(source));
    }
}
