use crate::error::{ErrorKind, MireError, Result};
use crate::lexer::{Token, TokenType};
use crate::parser::ast::{DataType, Expression, Identifier, Literal};
use std::collections::HashSet;

use super::Parser;

impl Parser {
    pub(super) fn expect_ident(&mut self) -> Result<String> {
        let surface = match self.peek().ttype {
            TokenType::Ident => return Ok(self.advance().value.unwrap_or_default()),
            TokenType::NewKw => "new",
            TokenType::DropKw => "drop",
            TokenType::MoveKw => "move",
            TokenType::OwnKw => "own",
            TokenType::Set => "set",
            TokenType::To => "to",
            TokenType::Is => "is",
            _ => return Err(self.error("Expected identifier")),
        };
        self.advance();
        Ok(surface.to_string())
    }

    /// Accept one segment of a module path, in a `load` statement or a
    /// `module` declaration.
    ///
    /// Strictly wider than `expect_ident`, and deliberately not a hand-kept list.
    /// A keyword is only a keyword in the position that gives it meaning — `in`
    /// is the membership operator in an expression (`x in y`) and nothing at all
    /// in a path — so a package is free to be called `in`, which is exactly what
    /// the standard library's stdin module does. Accepting the token here costs
    /// the operator nothing, because the operator is matched as a token in
    /// `parse_additive`, never as a name.
    ///
    /// Enumerating keywords here is how this regressed once already: an earlier
    /// revision listed `in`/`is`/`to`/`of` and replaced the `expect_ident` call
    /// in `parse_module_statement`, which quietly dropped the keywords
    /// `expect_ident` had always allowed there and took `module new` — the name
    /// of owl's project-scaffolding module — down with it. CI caught it. The
    /// rule is now "any token whose surface is a word", so a path segment is
    /// never narrower than an identifier, and the next keyword added to the
    /// language cannot break a path again.
    pub(super) fn expect_path_segment(&mut self) -> Result<String> {
        if self.check(TokenType::Ident) {
            return Ok(self.advance().value.unwrap_or_default());
        }

        let token = self.peek();
        let surface = self.token_surface(token.clone());
        if is_word_surface(&surface) {
            self.advance();
            return Ok(surface);
        }

        Err(self.error("Expected a module path segment"))
    }

    pub(super) fn expect_member_name(&mut self) -> Result<String> {
        if self.check(TokenType::Ident) {
            return Ok(self.advance().value.unwrap_or_default());
        }

        let token = self.peek();
        let surface = self.token_surface(token.clone());
        if is_word_surface(&surface) {
            self.advance();
            return Ok(surface);
        }

        Err(self.error("Expected identifier"))
    }

    pub(super) fn expect_int_literal(&mut self) -> Result<String> {
        if self.check(TokenType::IntLit) {
            Ok(self.advance().value.unwrap_or_default())
        } else {
            Err(self.error("Expected integer literal"))
        }
    }

    pub(super) fn expect_block_close(&mut self) -> Result<()> {
        if self.check(TokenType::Rbrace) || self.is_at_end() {
            self.advance();
            Ok(())
        } else {
            Err(self.error("Expected '}' to close a block"))
        }
    }

    pub(super) fn expect_block_open(&mut self) -> Result<()> {
        if self.check(TokenType::Lbrace) {
            self.advance();
            Ok(())
        } else {
            Err(self.error("Expected '{' to start a block"))
        }
    }

    pub(super) fn check_block_close(&self) -> bool {
        self.check(TokenType::Rbrace)
    }

    pub(super) fn expect(&mut self, token_type: TokenType) -> Result<()> {
        if self.check(token_type) {
            self.advance();
            Ok(())
        } else {
            Err(self.error(&format!(
                "Expected {:?} but found {:?}",
                token_type,
                self.peek().ttype
            )))
        }
    }

    pub(super) fn error_at(&self, line: usize, column: usize, message: &str) -> MireError {
        MireError::new(ErrorKind::Parser {
            span: crate::error::Span::new(line, column),
            message: message.to_string(),
        })
    }

    pub(super) fn error(&self, message: &str) -> MireError {
        let token = self.peek();
        self.error_at(token.line, token.column, message)
    }

    /// Whether a bracketed literal is a `key: value` map rather than a list.
    ///
    /// The colon is the discriminator, not the comma. Both forms use commas, so
    /// a comma test cannot tell `[1, 2, 3]` from `[a: 1, b: 2]`.
    ///
    /// It also has to be the colon: the old version tested for a comma at depth
    /// one, which assumed the scan started at the opening `[`. The caller has
    /// already consumed it, so depth never reached one, the test never fired,
    /// and the `key: value` form was unreachable -- `[a: 1]` then failed with
    /// "expected type", because the key's colon was read as a type ascription.
    ///
    /// Depth is relative to the literal's interior, so nested brackets and
    /// parentheses do not contribute a top-level colon.
    pub(super) fn bracket_contains_top_level_colon(&self) -> bool {
        let mut depth = 0usize;
        let mut index = self.pos;
        while let Some(token) = self.tokens.get(index) {
            match token.ttype {
                TokenType::Lbracket | TokenType::Lbrace | TokenType::Lparen => depth += 1,
                TokenType::Rbracket | TokenType::Rbrace | TokenType::Rparen => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                TokenType::Colon if depth == 0 => return true,
                _ => {}
            }
            index += 1;
        }
        false
    }

    pub(super) fn is_expression_start(&self, token: TokenType) -> bool {
        matches!(
            token,
            TokenType::Ident
                | TokenType::IntLit
                | TokenType::FloatLit
                | TokenType::CharLit
                | TokenType::StrLit
                | TokenType::BoolLit
                | TokenType::NoneLit
                | TokenType::SelfToken
                | TokenType::Use
                | TokenType::If
                | TokenType::Match
                | TokenType::Catch
                | TokenType::Lparen
                | TokenType::Lbracket
                | TokenType::Lbrace
                | TokenType::Minus
                | TokenType::Bang
                | TokenType::Amp
                | TokenType::Star
        )
    }

    pub(super) fn is_statement_terminator(&self) -> bool {
        matches!(
            self.peek().ttype,
            TokenType::Newline
                | TokenType::Rbrace
                | TokenType::Else
                | TokenType::Elif
                | TokenType::Eof
        )
    }

    pub(super) fn skip_newlines(&mut self) {
        while self.check(TokenType::Newline) {
            self.advance();
        }
    }

    pub(super) fn check(&self, token_type: TokenType) -> bool {
        !self.is_at_end() && self.peek().ttype == token_type
    }

    pub(super) fn peek(&self) -> Token {
        self.tokens
            .get(self.pos)
            .cloned()
            .unwrap_or(Token::new(TokenType::Eof, 0, 0))
    }

    pub(super) fn peek_n(&self, n: usize) -> Token {
        self.tokens
            .get(self.pos + n)
            .cloned()
            .unwrap_or(Token::new(TokenType::Eof, 0, 0))
    }

    pub(super) fn advance(&mut self) -> Token {
        let token = self.peek();
        if !self.is_at_end() {
            self.pos += 1;
        }
        token
    }

    pub(super) fn check_double_colon(&self) -> bool {
        self.check(TokenType::Colon) && self.peek_n(1).ttype == TokenType::Colon
    }

    /// Whether a token may be a segment of a name.
    ///
    /// The rule is the one `expect_member_name` applies: a token whose surface
    /// is a word. The two have to agree. The lookahead decides whether a `::`
    /// introduces another segment, and the parser then reads it — when the
    /// lookahead is narrower than the parser, a name like
    /// `arr::index::of::i64` stops at `index` and the rest of the
    /// declaration is read as a type annotation.
    ///
    /// A keyword is a word: `of`, `at`, `as` and `find` are keywords, but a
    /// name segment is never narrower than an identifier. The standard library
    /// names a function `arr::index::of::i64`, and a package is free to name
    /// a module `in` — the operator and the `for ... in` clause consume those
    /// tokens themselves, and a segment only follows `::`.
    pub(super) fn is_member_name_token(&self, token: &Token) -> bool {
        match token.ttype {
            TokenType::Ident => true,
            // A literal is not a name, even when it starts with a letter.
            TokenType::StrLit
            | TokenType::IntLit
            | TokenType::FloatLit
            | TokenType::CharLit
            | TokenType::BoolLit => false,
            _ => is_word_surface(&self.token_surface(token.clone())),
        }
    }
    /// The name of a declaration.
    ///
    /// An identifier, or a keyword the language spells as a word. The
    /// standard library names a function `find::from` and another one
    /// `unsafe::depth`, and a declaration name is never narrower than an
    /// identifier.
    pub(super) fn expect_decl_name(&mut self) -> Result<String> {
        if self.check(TokenType::Ident) {
            return Ok(self.advance().value.unwrap_or_default());
        }
        let token = self.peek();
        if !is_literal_token(token.ttype) {
            let surface = self.token_surface(token);
            if is_word_surface(&surface) {
                self.advance();
                return Ok(surface);
            }
        }
        Err(self.error("Expected identifier"))
    }

    pub(super) fn member_access_name(expr: &Expression) -> Option<String> {
        match expr {
            Expression::Identifier(Identifier { name, .. }) => Some(name.clone()),
            Expression::MemberAccess { target, member, .. } => {
                Self::member_access_name(target).map(|prefix| format!("{}.{}", prefix, member))
            }
            _ => None,
        }
    }

    pub(super) fn is_at_end(&self) -> bool {
        self.pos >= self.tokens.len() || self.peek().ttype == TokenType::Eof
    }

    pub(super) fn push_scope(&mut self) {
        self.scopes.push(HashSet::new());
    }

    pub(super) fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub(super) fn declare(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }

    pub(super) fn is_declared(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|scope| scope.contains(name))
    }

    pub(super) fn push_type_param_scope(&mut self, type_params: Vec<String>) {
        let mut scope = HashSet::new();
        for param in type_params {
            scope.insert(param);
        }
        self.type_param_scopes.push(scope);
    }

    pub(super) fn pop_type_param_scope(&mut self) {
        if self.type_param_scopes.len() > 1 {
            self.type_param_scopes.pop();
        }
    }

    pub(super) fn is_type_param(&self, name: &str) -> bool {
        self.type_param_scopes
            .iter()
            .rev()
            .any(|scope| scope.contains(name))
    }

    pub(super) fn token_surface(&self, token: Token) -> String {
        match token.ttype {
            TokenType::Ident
            | TokenType::IntLit
            | TokenType::FloatLit
            | TokenType::CharLit
            | TokenType::StrLit
            | TokenType::BoolLit => token.value.unwrap_or_default(),
            TokenType::NoneLit => "mu".to_string(),
            TokenType::Colon => ":".to_string(),
            TokenType::Comma => ",".to_string(),
            TokenType::Dot => ".".to_string(),
            TokenType::Plus => "+".to_string(),
            TokenType::Minus => "-".to_string(),
            TokenType::Star => "*".to_string(),
            TokenType::Slash => "/".to_string(),
            TokenType::Percent => "%".to_string(),
            TokenType::Eq => "==".to_string(),
            TokenType::Assign => "=".to_string(),
            TokenType::Neq => "!=".to_string(),
            TokenType::Gt => ">".to_string(),
            TokenType::Lt => "<".to_string(),
            TokenType::Gte => ">=".to_string(),
            TokenType::Lte => "<=".to_string(),
            TokenType::As => "as".to_string(),
            // The `@` sigil shares its token type with the `at` keyword, so
            // the surface is the token's own value: `@` is not a word, and
            // `at` is.
            TokenType::At => token.value.unwrap_or_else(|| "at".to_string()),
            TokenType::In => "in".to_string(),
            TokenType::Of => "of".to_string(),
            TokenType::To => "to".to_string(),
            TokenType::Is => "is".to_string(),
            TokenType::Find => "find".to_string(),
            TokenType::Set => "set".to_string(),
            TokenType::Cons => "cons".to_string(),
            TokenType::Mut => "mut".to_string(),
            TokenType::Const => "const".to_string(),
            TokenType::NewKw => "new".to_string(),
            TokenType::DropKw => "drop".to_string(),
            TokenType::MoveKw => "move".to_string(),
            TokenType::OwnKw => "own".to_string(),
            TokenType::Question => "?".to_string(),
            TokenType::Lparen => "(".to_string(),
            TokenType::Rparen => ")".to_string(),
            TokenType::Lbracket => "[".to_string(),
            TokenType::Rbracket => "]".to_string(),
            _ => token
                .value
                .unwrap_or_else(|| format!("{:?}", token.ttype).to_lowercase()),
        }
    }

    pub(super) fn coerce_dict_key_to_string(&self, expr: Expression) -> Expression {
        match expr {
            Expression::Identifier(Identifier { name, .. }) if !self.is_declared(&name) => {
                string_expr(&name)
            }
            other => other,
        }
    }
}

pub(super) fn identifier_expr_with_pos(name: &str, line: usize, column: usize) -> Expression {
    Expression::Identifier(Identifier {
        name: name.to_string(),
        data_type: DataType::Unknown,
        line,
        column,
    })
}

pub(super) fn string_expr(value: &str) -> Expression {
    Expression::Literal {
        lit: Literal::Str(value.to_string()),
        line: 0,
        column: 0,
    }
}

pub(super) fn data_type_name(data_type: &DataType) -> String {
    match data_type {
        DataType::I8 => "i8".to_string(),
        DataType::I16 => "i16".to_string(),
        DataType::I32 => "i32".to_string(),
        DataType::I64 => "i64".to_string(),
        DataType::U8 => "u8".to_string(),
        DataType::U16 => "u16".to_string(),
        DataType::U32 => "u32".to_string(),
        DataType::U64 => "u64".to_string(),
        DataType::I128 => "i128".to_string(),
        DataType::U128 => "u128".to_string(),
        DataType::F32 => "f32".to_string(),
        DataType::F64 => "f64".to_string(),
        DataType::Char => "char".to_string(),
        DataType::Str => "str".to_string(),
        DataType::Bool => "bool".to_string(),
        DataType::None => "mu".to_string(),
        DataType::Vector { element_type, .. } => format!("vec[{}]", data_type_name(element_type)),
        DataType::Map {
            key_type,
            value_type,
        } => format!(
            "map[{} {}]",
            data_type_name(key_type),
            data_type_name(value_type)
        ),
        DataType::Array { element_type, size } => {
            format!("arr[{} {}]", data_type_name(element_type), size)
        }
        DataType::Slice { element_type } => format!("slice[{}]", data_type_name(element_type)),
        DataType::Result { ok, err } => {
            format!("result[{} {}]", data_type_name(ok), data_type_name(err))
        }
        DataType::Maybe { inner } => {
            format!("maybe[{}]", data_type_name(inner))
        }
        DataType::Box { inner } => match inner.as_ref() {
            DataType::Unknown => "box".to_string(),
            other => format!("box[{}]", data_type_name(other)),
        },
        DataType::Atomic { inner } => match inner.as_ref() {
            DataType::Unknown => "atomic".to_string(),
            other => format!("atomic[{}]", data_type_name(other)),
        },
        DataType::StructNamed(name) | DataType::EnumNamed(name) | DataType::Generic(name) => {
            name.clone()
        }
        DataType::DynTrait {
            trait_name,
            type_args,
        } => {
            if type_args.is_empty() {
                format!("dyn {}", trait_name)
            } else {
                format!(
                    "dyn {}[{}]",
                    trait_name,
                    type_args
                        .iter()
                        .map(data_type_name)
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            }
        }
        _ => "unknown".to_string(),
    }
}

pub(super) fn concat_expressions(mut parts: Vec<Expression>) -> Expression {
    parts.retain(
        |part| !matches!(part, Expression::Literal { lit: Literal::Str(value), .. } if value.is_empty()),
    );

    if parts.is_empty() {
        return string_expr("");
    }

    if parts.len() == 1 {
        return parts.remove(0);
    }

    let mut expr = parts.remove(0);
    for part in parts {
        expr = Expression::BinaryOp {
            operator: "+".to_string(),
            left: Box::new(expr),
            right: Box::new(part),
            data_type: DataType::Str,
        };
    }
    expr
}

pub(super) fn is_word_surface(surface: &str) -> bool {
    surface
        .chars()
        .next()
        .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
}

/// Whether a token is a literal value.
///
/// A literal is not a name, even when it starts with a letter: a quoted
/// string is a value, and a name segment has to be something a program can
/// call.
pub(super) fn is_literal_token(ttype: TokenType) -> bool {
    matches!(
        ttype,
        TokenType::StrLit
            | TokenType::IntLit
            | TokenType::FloatLit
            | TokenType::CharLit
            | TokenType::BoolLit
    )
}

pub fn apply_vector_type_to_list(
    expr: &mut Expression,
    element_type: Box<DataType>,
    dynamic: bool,
) {
    if let Expression::List {
        elements: _,
        element_type: el,
        data_type: dt,
    } = expr
    {
        *el = (*element_type).clone();
        *dt = DataType::Vector {
            element_type,
            dynamic,
        };
    }
}

pub fn apply_map_type_to_dict(
    expr: &mut Expression,
    key_type: Box<DataType>,
    value_type: Box<DataType>,
) {
    if let Expression::Dict {
        entries: _,
        key_type: kt,
        value_type: vt,
        data_type: dt,
    } = expr
    {
        *kt = (*key_type).clone();
        *vt = (*value_type).clone();
        *dt = DataType::Map {
            key_type,
            value_type,
        };
    } else if let Expression::List { elements, .. } = expr
        && elements.is_empty()
    {
        *expr = Expression::Dict {
            entries: Vec::new(),
            key_type: (*key_type).clone(),
            value_type: (*value_type).clone(),
            data_type: DataType::Map {
                key_type,
                value_type,
            },
        };
    }
}
