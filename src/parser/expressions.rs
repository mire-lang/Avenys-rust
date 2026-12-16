use crate::error::Result;
use crate::lexer::{Token, TokenType};
use crate::parser::ast::{AssignmentTarget, DataType, Expression, Identifier, Literal, Statement};

use super::Parser;
use super::helpers::string_expr;
use super::syntax::{contains_self_placeholder, replace_self_placeholder};

impl Parser {
    pub(super) fn parse_expression(&mut self) -> Result<Expression> {
        let expr = self.parse_pipeline_free_expression()?;
        self.parse_optional_type_ascription(expr)
    }

    pub(super) fn parse_pipeline_free_expression(&mut self) -> Result<Expression> {
        self.parse_or()
    }

    fn parse_optional_type_ascription(&mut self, expr: Expression) -> Result<Expression> {
        if !self.check(TokenType::Colon) {
            return Ok(expr);
        }

        self.advance();
        let data_type = self.parse_type()?;
        self.apply_type_ascription(expr, data_type)
    }

    /// True when the cursor sits on something that continues the current
    /// expression, meaning an ascription just parsed belongs to the operand
    /// rather than to the whole expression.
    fn at_operator_continuing_expression(&self) -> bool {
        matches!(
            self.peek().ttype,
            TokenType::Plus
                | TokenType::Minus
                | TokenType::Star
                | TokenType::Slash
                | TokenType::Percent
                | TokenType::Eq
                | TokenType::Neq
                | TokenType::Gt
                | TokenType::Lt
                | TokenType::Gte
                | TokenType::Lte
                | TokenType::AmpAmp
                | TokenType::PipePipe
                | TokenType::Xor
                | TokenType::LShift
                | TokenType::RShift
                | TokenType::Pipeline
                | TokenType::PipelineSafe
                | TokenType::Dot
                | TokenType::Question
                | TokenType::PlusAssign
                | TokenType::MinusAssign
                | TokenType::StarAssign
                | TokenType::SlashAssign
                | TokenType::PercentAssign
        )
    }

    fn apply_type_ascription(
        &self,
        mut expr: Expression,
        data_type: DataType,
    ) -> Result<Expression> {
        // A value ascribed to a box type is put in a box: `x :box[T]`
        // allocates the cell that holds the value. The ascription has to be an
        // expression of its own, because the step that puts the value on the
        // heap belongs to the ascription -- a plain identifier carries no
        // such step, and the value would be read as a box without being one.
        if matches!(data_type, DataType::Box { .. }) {
            return Ok(Expression::Ascription {
                expr: Box::new(expr),
                target: data_type.clone(),
                data_type,
                explicit: false,
            });
        }
        match &mut expr {
            Expression::Identifier(ident) => ident.data_type = data_type.clone(),
            Expression::BinaryOp {
                data_type: slot, ..
            }
            | Expression::UnaryOp {
                data_type: slot, ..
            }
            | Expression::NamedArg {
                data_type: slot, ..
            }
            | Expression::Call {
                name_line: 0,
                name_column: 0,
                data_type: slot,
                ..
            }
            | Expression::List {
                data_type: slot, ..
            }
            | Expression::Dict {
                data_type: slot, ..
            }
            | Expression::Index {
                data_type: slot, ..
            }
            | Expression::MemberAccess {
                data_type: slot, ..
            }
            | Expression::Pipeline {
                data_type: slot, ..
            }
            | Expression::Match {
                data_type: slot, ..
            }
            | Expression::EnumVariantPath {
                data_type: slot, ..
            }
            | Expression::EnumVariant {
                data_type: slot, ..
            }
            | Expression::Try {
                data_type: slot, ..
            }
            | Expression::Ok {
                data_type: slot, ..
            }
            | Expression::Err {
                data_type: slot, ..
            } => {
                *slot = data_type.clone();
            }
            Expression::Closure { return_type, .. } => {
                *return_type = data_type.clone();
            }
            // Literals (and any node without a mutable `data_type` slot) cannot
            // carry the ascription inline, so wrap them in an `Ascription` node
            // that the typechecker and lower turn into a real conversion.
            Expression::Literal { .. } => {
                return Ok(Expression::Ascription {
                    expr: Box::new(expr),
                    target: data_type.clone(),
                    data_type: data_type.clone(),
                    explicit: false,
                });
            }
            _ => {}
        }

        if let Expression::List {
            elements,
            element_type,
            ..
        } = &mut expr
        {
            match &data_type {
                DataType::Array {
                    element_type: explicit,
                    ..
                }
                | DataType::Vector {
                    element_type: explicit,
                    ..
                }
                | DataType::Slice {
                    element_type: explicit,
                } => {
                    *element_type = *explicit.clone();
                }
                DataType::Map {
                    key_type,
                    value_type,
                } if elements.is_empty() => {
                    expr = Expression::Dict {
                        entries: Vec::new(),
                        key_type: (**key_type).clone(),
                        value_type: (**value_type).clone(),
                        data_type: data_type.clone(),
                    };
                    return Ok(expr);
                }
                _ => {}
            }
        }

        Ok(expr)
    }

    pub(super) fn parse_postfix(&mut self) -> Result<Expression> {
        let mut expr = self.parse_primary()?;

        loop {
            if self.check(TokenType::Bang) {
                let (name, name_line, name_column) = match &expr {
                    Expression::Identifier(Identifier {
                        name, line, column, ..
                    }) => (name.clone(), *line, *column),
                    // A hierarchical name (`assert::eq`) arrives as a member
                    // access: the macro is the function at the end of that
                    // path, and the call carries the whole path.
                    Expression::MemberAccess { target, .. } => {
                        let Some(name) = Self::member_access_name(&expr) else {
                            return Err(
                                self.error("macro invocation requires a function name before '!'")
                            );
                        };
                        let (line, column) = match target.as_ref() {
                            Expression::Identifier(Identifier { line, column, .. }) => {
                                (*line, *column)
                            }
                            _ => (0, 0),
                        };
                        (name, line, column)
                    }
                    _ => {
                        return Err(
                            self.error("macro invocation requires a function name before '!'")
                        );
                    }
                };
                self.advance(); // !
                if !self.check(TokenType::Lparen) {
                    return Err(self.error(&format!(
                        "macro '{name}!' must be invoked with arguments: {name}!(...)"
                    )));
                }
                let args = self.parse_call_arguments()?;
                let inner = Expression::Call {
                    name,
                    args,
                    type_args: Vec::new(),
                    name_line,
                    name_column,
                    data_type: DataType::Unknown,
                };
                expr = Expression::MacroCall {
                    inner: Box::new(inner),
                };
                continue;
            }

            if self.check(TokenType::Lbracket) && self.bracket_followed_by_lparen() {
                let call_target = match &expr {
                    Expression::Identifier(Identifier { name, .. }) => Some(name.clone()),
                    Expression::MemberAccess { .. } => Self::member_access_name(&expr),
                    _ => None,
                };
                if let Some(name) = call_target {
                    let type_args = self.parse_type_args()?;
                    if !self.check(TokenType::Lparen) {
                        return Err(self.error("'(' expected after type arguments"));
                    }
                    let args = self.parse_call_arguments()?;
                    expr = Expression::Call {
                        name,
                        args,
                        type_args,
                        name_line: 0,
                        name_column: 0,
                        data_type: DataType::Unknown,
                    };
                    continue;
                }
            }

            if self.check(TokenType::Dot) {
                self.advance();
                // A tuple field is positional: `pair.0`, `pair.1`. The lexer
                // reads `0.1` after a dot as a float literal, so a chain of
                // positional fields arrives as one `0.1` and is split here.
                let member = match self.peek().ttype {
                    TokenType::IntLit | TokenType::FloatLit => {
                        self.advance().value.unwrap_or_default()
                    }
                    _ => self.expect_member_name()?,
                };
                let segments: Vec<String> = if member.contains('.') {
                    member.split('.').map(ToString::to_string).collect()
                } else {
                    vec![member]
                };
                for segment in segments {
                    expr = Expression::MemberAccess {
                        target: Box::new(expr),
                        member: segment,
                        data_type: DataType::Unknown,
                    };
                }
                continue;
            }

            if self.check_double_colon() && self.is_member_name_token(&self.peek_n(2)) {
                self.advance();
                self.advance();
                let member = self.expect_member_name()?;
                expr = Expression::MemberAccess {
                    target: Box::new(expr),
                    member,
                    data_type: DataType::Unknown,
                };
                continue;
            }

            if self.check(TokenType::Question) {
                self.advance();
                expr = Expression::Try {
                    expr: Box::new(expr),
                    data_type: DataType::Unknown,
                };
                continue;
            }

            // Index operator: p[i] for pointer/array indexing
            // Only apply to non-literal expressions (variables, pointers, calls, etc.)
            // Literal lists/dicts like [1, 2] or {a: 1} should not be indexable,
            // and neither should scalar literals: `f("cmd" ["arg"])` is two
            // space-separated arguments, not an index into the string literal.
            if self.check(TokenType::Lbracket)
                && !matches!(
                    expr,
                    Expression::List { .. } | Expression::Dict { .. } | Expression::Literal { .. }
                )
            {
                self.advance();
                self.skip_newlines();
                let index = self.parse_additive()?;
                self.expect(TokenType::Rbracket)?;
                expr = Expression::Index {
                    target: Box::new(expr),
                    index: Box::new(index),
                    data_type: DataType::Unknown,
                };
                continue;
            }

            // An explicit cast: `value as T`. It is a postfix form, so it
            // binds to the operand the way a type ascription does:
            // `a + b as i64` casts `b`, not the sum.
            if self.check(TokenType::As) {
                self.advance();
                let target = self.parse_type()?;
                expr = Expression::Ascription {
                    expr: Box::new(expr),
                    data_type: target.clone(),
                    target,
                    explicit: true,
                };
                continue;
            }

            if self.check(TokenType::Lparen) {
                let call_target = match &expr {
                    Expression::Identifier(Identifier { name, .. }) => Some(name.clone()),
                    Expression::MemberAccess { .. } => Self::member_access_name(&expr),
                    Expression::EnumVariantPath {
                        enum_name,
                        variant_name,
                        ..
                    } => Some(format!("{}.{}", enum_name, variant_name)),
                    _ => None,
                };
                if let Some(name) = call_target {
                    if name == "ok" || name == "err" || name == "some" {
                        let args = self.parse_call_arguments()?;
                        let value = if args.is_empty() {
                            Expression::Literal {
                                lit: Literal::None,
                                line: 0,
                                column: 0,
                            }
                        } else if args.len() == 1 {
                            args.into_iter().next().unwrap()
                        } else {
                            Expression::Tuple {
                                elements: args,
                                data_type: DataType::Unknown,
                            }
                        };
                        expr = if name == "ok" {
                            Expression::Ok {
                                value: Box::new(value),
                                data_type: DataType::Unknown,
                            }
                        } else if name == "err" {
                            Expression::Err {
                                value: Box::new(value),
                                data_type: DataType::Unknown,
                            }
                        } else {
                            Expression::Some {
                                value: Box::new(value),
                                data_type: DataType::Unknown,
                            }
                        };
                        continue;
                    }
                    let (name_line, name_column) = match &expr {
                        Expression::Identifier(ident) => (ident.line, ident.column),
                        _ => (0, 0),
                    };
                    if matches!(name.as_str(), "dasu" | "ireru") {
                        expr = self.parse_io_call(name)?;
                    } else {
                        let args = self.parse_call_arguments()?;
                        expr = Expression::Call {
                            name,
                            args,
                            type_args: Vec::new(),
                            name_line,
                            name_column,
                            data_type: DataType::Unknown,
                        };
                    }
                } else {
                    let args = self.parse_call_arguments()?;
                    let mut call_args = vec![expr];
                    call_args.extend(args);
                    expr = Expression::Call {
                        name: "call".to_string(),
                        args: call_args,
                        type_args: Vec::new(),
                        name_line: 0,
                        name_column: 0,
                        data_type: DataType::Unknown,
                    };
                }
                continue;
            }

            // A type ascription binds to the OPERAND, not to the whole binary
            // expression.
            //
            // It used to be parsed only at the outermost level, after every
            // binary operator had been consumed, which made `10 :i64 / z` a
            // syntax error: parse_or stopped at the `:` before ever seeing the
            // `/`, the ascription took `10 :i64`, and the `/` was then left
            // dangling. With `*` it was worse than a syntax error -- `*` in that
            // position is a dereference, so `10 :i64 * z` failed with "cannot
            // dereference non-reference type I64", which points at the literal
            // rather than at the missing parentheses.
            //
            // Handling it here makes `a :T + b` parse as `(a :T) + b`, which is
            // what a postfix type annotation means everywhere else. The
            // outermost parse_optional_type_ascription is left in place: it is
            // what ascribes a parenthesised or already-complete expression such
            // as `(a + b) :u8`, where there is no operand left to bind to.
            // A type ascription binds to the OPERAND when something continues
            // the expression past it, and to the WHOLE expression otherwise.
            //
            // It used to be parsed only at the outermost level, after every
            // binary operator had been consumed, which made `10 :i64 / z` a
            // syntax error: parse_or stopped at the `:` before ever seeing the
            // `/`, the ascription took `10 :i64`, and the `/` was left dangling.
            // With `*` it was worse than a syntax error -- `*` in that position
            // is a dereference, so `10 :i64 * z` failed with "cannot dereference
            // non-reference type I64", pointing at the literal rather than at
            // the missing parentheses.
            //
            // The two readings cannot simply be separated by precedence, because
            // both are wanted depending on what follows:
            //
            //   10 :i64 / z      the ascription takes `10`, or `/ z` is orphaned
            //   i == n :bool     the ascription takes the comparison, since
            //                     ascribing `n` would compare an i64 with a bool
            //   i == n :bool mut the `mut` belongs to the binding, not the expr
            //
            // So the colon is speculatively parsed here and the decision is made
            // afterwards: if a binary operator follows, the ascription belonged
            // to this operand and is kept; otherwise the tokens are put back and
            // the enclosing level ascribes the whole expression, which is what
            // it always did.
            if self.check(TokenType::Colon) && self.key_value_literal_depth == 0 {
                let resume_pos = self.pos;
                let undecided = expr.clone();
                self.advance();
                let data_type = self.parse_type()?;
                if let Ok(ascribed) = self.apply_type_ascription(expr, data_type)
                    && self.at_operator_continuing_expression()
                {
                    expr = ascribed;
                    continue;
                }
                self.pos = resume_pos;
                expr = undecided;
            }

            break;
        }

        Ok(expr)
    }

    pub(super) fn parse_use_expr(&mut self) -> Result<Expression> {
        self.expect(TokenType::Use)?;
        // `use! module::symbol(args)` — mandatory wrapper for calling a symbol
        // exposed by `load!`/`load`. The inner expression is the qualified
        // call; enforcement of the `use!` requirement happens during typeck.
        if self.check(TokenType::Bang) {
            self.advance();
            let expr = self.parse_pipeline_free_expression()?;
            return Ok(Expression::UseMacro {
                inner: Box::new(expr),
            });
        }
        let expr = self.parse_pipeline_free_expression()?;

        let result = if let Expression::Identifier(ident) = expr {
            Expression::Call {
                name: ident.name.clone(),
                args: Vec::new(),
                type_args: Vec::new(),
                name_line: 0,
                name_column: 0,
                data_type: DataType::Unknown,
            }
        } else {
            expr
        };
        let mut final_expr = result;
        while self.check(TokenType::Pipeline) || self.check(TokenType::PipelineSafe) {
            let is_safe = self.check(TokenType::PipelineSafe);
            self.advance();
            let stage = self.parse_pipeline_free_expression()?;
            final_expr = self.apply_pipeline(final_expr, stage, is_safe)?;
        }
        Ok(final_expr)
    }

    pub(super) fn parse_expression_until_block_open(&mut self) -> Result<Expression> {
        let slice = self.slice_until_block_boundary(super::BlockBoundary::Open);
        let mut parser = self.subparser_from_slice(slice);
        parser.parse_expression()
    }

    /// Parses the guard of a `match` arm (`when` clause).
    ///
    /// The guard ends at whichever arm separator comes first: the `{` of a
    /// block arm or the `=>` of an arrow arm. A guard that itself contains a
    /// top-level pipeline has to be parenthesised, because `=>` is both the
    /// pipeline operator and the arrow-arm separator.
    pub(super) fn parse_match_guard(&mut self) -> Result<Expression> {
        let start = self.pos;
        let mut depth_paren = 0usize;
        let mut depth_bracket = 0usize;
        let mut depth_brace = 0usize;

        while !self.is_at_end() {
            match self.peek().ttype {
                TokenType::Lparen => depth_paren += 1,
                TokenType::Rparen => depth_paren = depth_paren.saturating_sub(1),
                TokenType::Lbracket => depth_bracket += 1,
                TokenType::Rbracket => depth_bracket = depth_bracket.saturating_sub(1),
                TokenType::Lbrace if depth_paren == 0 && depth_bracket == 0 => {
                    if depth_brace == 0 {
                        break;
                    }
                    depth_brace += 1;
                }
                TokenType::Rbrace if depth_paren == 0 && depth_bracket == 0 => {
                    if depth_brace == 0 {
                        break;
                    }
                    depth_brace = depth_brace.saturating_sub(1);
                }
                TokenType::Pipeline
                    if depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 =>
                {
                    break;
                }
                _ => {}
            }
            self.advance();
        }

        let end = self.pos;
        let mut slice = self.tokens[start..end].to_vec();
        slice.push(Token::new(
            TokenType::Eof,
            self.peek().line,
            self.peek().column,
        ));
        let mut parser = self.subparser_from_slice(slice);
        parser.parse_expression()
    }

    pub(super) fn parse_expression_until_block_close(&mut self) -> Result<Expression> {
        let slice = self.slice_until_block_boundary(super::BlockBoundary::Close);
        let mut parser = self.subparser_from_slice(slice);
        parser.parse_expression()
    }

    pub(super) fn parse_statements_until_block_close(&mut self) -> Result<Vec<Statement>> {
        let slice = self.slice_until_block_boundary(super::BlockBoundary::Close);
        let mut parser = self.subparser_from_slice(slice);
        parser.push_scope();
        Ok(parser.parse()?.statements)
    }

    fn slice_until_block_boundary(&mut self, boundary: super::BlockBoundary) -> Vec<Token> {
        let start = self.pos;
        let mut depth_paren = 0usize;
        let mut depth_bracket = 0usize;
        let mut depth_brace = 0usize;

        while !self.is_at_end() {
            match self.peek().ttype {
                TokenType::Lparen => depth_paren += 1,
                TokenType::Rparen => depth_paren = depth_paren.saturating_sub(1),
                TokenType::Lbracket => depth_bracket += 1,
                TokenType::Rbracket => depth_bracket = depth_bracket.saturating_sub(1),
                TokenType::Lbrace if depth_paren == 0 && depth_bracket == 0 => match boundary {
                    super::BlockBoundary::Open if depth_brace == 0 => break,
                    super::BlockBoundary::Open | super::BlockBoundary::Close => depth_brace += 1,
                },
                TokenType::Rbrace if depth_paren == 0 && depth_bracket == 0 => {
                    if matches!(boundary, super::BlockBoundary::Close) && depth_brace == 0 {
                        break;
                    }
                    depth_brace = depth_brace.saturating_sub(1);
                }
                _ => {}
            }
            self.advance();
        }

        let end = self.pos;
        let mut slice = self.tokens[start..end].to_vec();
        slice.push(Token::new(
            TokenType::Eof,
            self.peek().line,
            self.peek().column,
        ));
        slice
    }

    fn subparser_from_slice(&self, slice: Vec<Token>) -> Parser {
        let mut parser = Parser::new(slice);
        parser.scopes = self.scopes.clone();
        parser.enum_names = self.enum_names.clone();
        parser.enum_variant_owners = self.enum_variant_owners.clone();
        parser.nominal_type_names = self.nominal_type_names.clone();
        parser.method_context = self.method_context;
        parser.type_param_scopes = self.type_param_scopes.clone();
        parser
    }

    pub(super) fn parse_call_arguments(&mut self) -> Result<Vec<Expression>> {
        self.expect(TokenType::Lparen)?;
        let args = self.parse_expression_list_until(TokenType::Rparen)?;
        self.expect(TokenType::Rparen)?;
        Ok(args)
    }

    pub(super) fn parse_enum_variant_arguments(&mut self) -> Result<Vec<Expression>> {
        self.expect(TokenType::Lparen)?;
        let mut args = Vec::new();
        while !self.check(TokenType::Rparen) && !self.is_at_end() {
            if self.check(TokenType::Comma) {
                self.advance();
                continue;
            }

            if self.check(TokenType::Ident) && self.peek_n(1).ttype == TokenType::Colon {
                let name = self.expect_ident()?;
                self.expect(TokenType::Colon)?;
                args.push(Expression::NamedArg {
                    name,
                    value: Box::new(self.parse_expression()?),
                    data_type: DataType::Unknown,
                });
            } else {
                args.push(self.parse_expression()?);
            }

            if self.check(TokenType::Comma) {
                self.advance();
            }
        }
        self.expect(TokenType::Rparen)?;
        Ok(args)
    }

    pub(super) fn parse_expression_list_until(
        &mut self,
        terminator: TokenType,
    ) -> Result<Vec<Expression>> {
        let mut args = Vec::new();
        while !self.check(terminator) && !self.is_at_end() {
            if self.check(TokenType::Comma) {
                self.advance();
                continue;
            }

            if self.check(TokenType::Ident)
                && self
                    .tokens
                    .get(self.pos + 1)
                    .is_some_and(|tok| tok.ttype == TokenType::Assign)
            {
                let name = self.expect_ident()?;
                self.expect(TokenType::Assign)?;
                args.push(Expression::NamedArg {
                    name,
                    value: Box::new(self.parse_expression()?),
                    data_type: DataType::Unknown,
                });
            } else {
                args.push(self.parse_expression()?);
            }

            if self.check(TokenType::Comma) {
                self.advance();
            }
        }
        Ok(args)
    }

    fn parse_io_call(&mut self, name: String) -> Result<Expression> {
        self.expect(TokenType::Lparen)?;
        let mut args = self.parse_expression_list_until(TokenType::Rparen)?;
        self.expect(TokenType::Rparen)?;

        for arg in &mut args {
            self.normalize_io_argument(arg)?;
        }

        let data_type = if self.check(TokenType::Colon) {
            self.advance();
            self.parse_type()?
        } else {
            DataType::Str
        };

        Ok(Expression::Call {
            name,
            args,
            type_args: Vec::new(),
            name_line: 0,
            name_column: 0,
            data_type,
        })
    }

    fn normalize_io_argument(&self, expr: &mut Expression) -> Result<()> {
        if let Expression::Literal {
            lit: Literal::Str(value),
            ..
        } = expr
            && value.contains('{')
        {
            *expr = super::helpers::concat_expressions(self.parse_string_template_parts(value)?);
        }

        Ok(())
    }

    fn parse_string_template_parts(&self, value: &str) -> Result<Vec<Expression>> {
        let mut parts = Vec::new();

        if !value.contains('{') {
            parts.push(string_expr(value));
            return Ok(parts);
        }

        let bytes = value.as_bytes();
        let mut i = 0;
        let mut current_text = String::new();

        while i < bytes.len() {
            let b = bytes[i];

            if b == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                current_text.push('{');
                i += 2;
            } else if b == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                current_text.push('}');
                i += 2;
            } else if b == b'{' {
                if !current_text.is_empty() {
                    parts.push(string_expr(&current_text));
                    current_text.clear();
                }

                let inner_start = i + 1;
                let mut depth = 1;
                let mut paren_depth = 0;
                i += 1;

                while i < bytes.len() && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' if paren_depth == 0 => {
                            depth -= 1;
                        }
                        b'(' => paren_depth += 1,
                        b')' if paren_depth > 0 => paren_depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }

                if depth != 0 {
                    return Err(self.error("Unclosed interpolation in template string"));
                }

                let inner = &value[inner_start..i - 1];
                let interp = self.parse_interpolation_source(inner)?;
                parts.push(interp);
            } else {
                current_text.push(b as char);
                i += 1;
            }
        }

        if !current_text.is_empty() {
            parts.push(string_expr(&current_text));
        }

        if parts.is_empty() {
            parts.push(string_expr(value));
        }

        Ok(parts)
    }

    fn parse_interpolation_source(&self, source: &str) -> Result<Expression> {
        let mut parser = Parser::new(crate::lexer::tokenize(source)?);
        parser.scopes = self.scopes.clone();
        parser.enum_names = self.enum_names.clone();
        parser.enum_variant_owners = self.enum_variant_owners.clone();
        parser.nominal_type_names = self.nominal_type_names.clone();
        parser.method_context = self.method_context;

        let expr = parser.parse_expression()?;
        if parser.check(TokenType::Colon) {
            parser.advance();
            let mut spec = String::new();
            while !parser.is_at_end() {
                let token = parser.advance();
                spec.push_str(&parser.token_surface(token));
            }
            return Ok(Expression::Call {
                name: "__mire_fmt".to_string(),
                args: vec![expr, string_expr(&spec)],
                type_args: Vec::new(),
                name_line: 0,
                name_column: 0,
                data_type: DataType::Str,
            });
        }

        parser.skip_newlines();
        if !parser.is_at_end() {
            return Err(self.error("Invalid interpolation in template string"));
        }

        Ok(Expression::Call {
            name: "str".to_string(),
            args: vec![expr],
            type_args: Vec::new(),
            name_line: 0,
            name_column: 0,
            data_type: DataType::Str,
        })
    }

    pub(super) fn parse_param_list(&mut self) -> Result<Vec<(String, DataType)>> {
        let mut params = Vec::new();
        while !self.check(TokenType::Rparen) && !self.is_at_end() {
            let name = if self.check(TokenType::SelfToken) {
                self.advance();
                "self".to_string()
            } else {
                self.expect_ident()?
            };

            let mut is_mutable = false;
            let data_type = if self.check(TokenType::Colon) {
                self.advance();
                let data_type = self.parse_type()?;
                if self.check(TokenType::Mut) {
                    self.advance();
                    is_mutable = true;
                }
                data_type
            } else {
                DataType::Unknown
            };
            // `self mut` names a receiver the method may write to. The
            // receiver is a pointer to the object, so the marker says what the
            // method is allowed to do with it, not how it is passed.
            if !is_mutable && self.check(TokenType::Mut) {
                self.advance();
                is_mutable = true;
            }

            let data_type = if is_mutable && name == "self" {
                DataType::RefMut {
                    inner: Box::new(DataType::Unknown),
                }
            } else {
                data_type
            };

            params.push((name, data_type));
            if self.check(TokenType::Comma) {
                self.advance();
            }
        }
        Ok(params)
    }

    pub(super) fn parse_bracket_literal(&mut self) -> Result<Expression> {
        self.expect(TokenType::Lbracket)?;
        if self.check(TokenType::Rbracket) {
            self.advance();
            return Ok(Expression::List {
                elements: Vec::new(),
                element_type: DataType::Unknown,
                data_type: DataType::List,
            });
        }

        let is_key_value = self.bracket_contains_top_level_colon();
        if is_key_value {
            let mut entries = Vec::new();
            while !self.check(TokenType::Rbracket) && !self.is_at_end() {
                self.key_value_literal_depth += 1;
                let parsed_key = self.parse_pipeline_free_expression()?;
                self.key_value_literal_depth -= 1;
                let key = self.coerce_dict_key_to_string(parsed_key);
                // The separator is punctuation and has to be consumed here, the
                // way the brace form does. Leaving it meant the value parse
                // started on the colon.
                self.expect(TokenType::Colon)?;
                // parse_expression, not the pipeline-free variant: the postfix
                // hands a trailing ascription back to the enclosing level when
                // no operator follows it, and this level has to be one that
                // applies it.
                let value = self.parse_expression()?;
                entries.push((key, value));
                if self.check(TokenType::Comma) {
                    self.advance();
                }
            }
            self.expect(TokenType::Rbracket)?;
            Ok(Expression::Dict {
                entries,
                key_type: DataType::Unknown,
                value_type: DataType::Unknown,
                data_type: DataType::Dict,
            })
        } else {
            let mut elements = Vec::new();
            while !self.check(TokenType::Rbracket) && !self.is_at_end() {
                let before = self.pos;
                elements.push(self.parse_expression()?);
                // Both separators are accepted. The space-separated form
                // `[1 2 3]` is the one the corpus is written in, and taking the
                // comma as mandatory broke every one of those; the comma-
                // separated form was the one that did not parse at all, because
                // the loop parsed an element, stopped on the comma, and then
                // tried to read the comma as the next element.
                //
                // The position guard is what keeps a malformed element from
                // spinning the loop forever.
                if self.check(TokenType::Comma) {
                    self.advance();
                } else if self.pos == before {
                    break;
                }
            }
            self.expect(TokenType::Rbracket)?;
            Ok(Expression::List {
                elements,
                element_type: DataType::Unknown,
                data_type: DataType::List,
            })
        }
    }

    pub(super) fn parse_brace_literal(&mut self) -> Result<Expression> {
        self.expect(TokenType::Lbrace)?;
        let mut entries = Vec::new();

        while !self.check(TokenType::Rbrace) && !self.is_at_end() {
            // Only the KEY is shielded. The colon after it is punctuation, but
            // an ascription on the value is still an ascription, and a guard
            // around the whole loop silently took that one too.
            self.key_value_literal_depth += 1;
            let parsed_key = self.parse_pipeline_free_expression()?;
            self.key_value_literal_depth -= 1;
            let key = self.coerce_dict_key_to_string(parsed_key);
            self.expect(TokenType::Colon)?;
            // See the bracket form above: the value needs the outer ascription.
            let value = self.parse_expression()?;
            entries.push((key, value));

            if self.check(TokenType::Comma) {
                self.advance();
                continue;
            }
        }

        self.expect(TokenType::Rbrace)?;
        Ok(Expression::Dict {
            entries,
            key_type: DataType::Unknown,
            value_type: DataType::Unknown,
            data_type: DataType::Dict,
        })
    }

    pub(super) fn apply_pipeline(
        &self,
        input: Expression,
        stage: Expression,
        safe: bool,
    ) -> Result<Expression> {
        let had_self_placeholder = contains_self_placeholder(&stage);
        let processed_stage = if had_self_placeholder {
            replace_self_placeholder(stage, &input)
        } else {
            stage
        };

        if had_self_placeholder && !safe {
            return Ok(processed_stage);
        }

        Ok(Expression::Pipeline {
            input: Box::new(input),
            stage: Box::new(processed_stage),
            safe,
            data_type: DataType::Unknown,
        })
    }

    pub(super) fn parse_assignment_target(&mut self) -> Result<AssignmentTarget> {
        // `*p = v` stores through a pointer. Reading through one already parsed
        // as an expression, so without this branch a store had to be written as
        // a runtime helper call.
        if self.check(TokenType::Star) {
            self.advance();
            let target = self.parse_unary()?;
            return Ok(AssignmentTarget::Dereference {
                target: Box::new(target),
            });
        }

        let mut target = if self.check(TokenType::SelfToken) {
            self.advance();
            "self".to_string()
        } else {
            self.expect_ident()?
        };

        while self.check(TokenType::Dot) {
            self.advance();
            target.push('.');
            match self.peek().ttype {
                TokenType::IntLit | TokenType::FloatLit => {
                    target.push_str(&self.advance().value.unwrap_or_default());
                }
                _ => target.push_str(&self.expect_ident()?),
            }
        }

        let base = if target.contains('.') {
            AssignmentTarget::Field(target)
        } else {
            AssignmentTarget::Variable(target)
        };

        if self.check(TokenType::At) || self.check(TokenType::Lbracket) {
            let index = if self.check(TokenType::At) {
                self.advance();
                self.parse_additive()?
            } else {
                self.advance();
                let index = self.parse_expression()?;
                self.expect(TokenType::Rbracket)?;
                index
            };
            Ok(AssignmentTarget::Index {
                target: Box::new(base.as_expression()),
                index: Box::new(index),
            })
        } else {
            Ok(base)
        }
    }
}
