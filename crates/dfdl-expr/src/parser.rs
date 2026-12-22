//! A recursive-descent parser for the DFDL subset of XPath 2.0 (spec 18.4).
//!
//! The parser resolves names with the [`StaticContext`] and performs the static checks that
//! do not need the schema: function arity, unsupported syntax, and type errors between
//! operands whose types are known (literals, constructors and function results).

use crate::ast::*;
use crate::lexer::{Token, TokenKind};
use crate::{ExprError, StaticContext, UnqualifiedPathStepPolicy};
use bigdecimal::BigDecimal;
use dfdl_core::qname::ns;
use dfdl_core::{PrimType, QName, Value};
use num_bigint::BigInt;
use std::str::FromStr;

/// Parses a token list into an expression.
pub fn parse(tokens: &[Token], sctx: &StaticContext<'_>) -> Result<Expr, ExprError> {
    if tokens.is_empty() {
        return Err(ExprError::static_err("The expression is empty"));
    }
    let mut p = Parser { toks: tokens, pos: 0, sctx };
    let e = p.expr()?;
    if let Some(t) = p.peek() {
        return Err(p.unexpected(t));
    }
    Ok(e)
}

struct Parser<'t, 's> {
    toks: &'t [Token],
    pos: usize,
    sctx: &'t StaticContext<'s>,
}

/// Unprefixed function names that XPath reserves for kind tests and other syntax.
const KIND_TESTS: &[&str] = &[
    "node",
    "text",
    "comment",
    "processing-instruction",
    "element",
    "attribute",
    "schema-element",
    "schema-attribute",
    "document-node",
    "item",
    "empty-sequence",
];

fn unsupported_axis(axis: &str) -> ExprError {
    ExprError::static_err(format!(
        "Unsupported axis {axis}: DFDL expressions have only the child, self and parent axes"
    ))
}

fn wildcard_error() -> ExprError {
    ExprError::static_err("Wildcards ('*') are unsupported: the DFDL expression syntax has no wildcards")
}

const UNSUPPORTED_AXES: &[&str] = &[
    "ancestor",
    "ancestor-or-self",
    "attribute",
    "descendant",
    "descendant-or-self",
    "following",
    "following-sibling",
    "namespace",
    "preceding",
    "preceding-sibling",
];

impl<'t, 's> Parser<'t, 's> {
    fn peek(&self) -> Option<&'t Token> {
        self.toks.get(self.pos)
    }

    fn peek_kind(&self) -> Option<&'t TokenKind> {
        self.toks.get(self.pos).map(|t| &t.kind)
    }

    fn peek_kind_at(&self, n: usize) -> Option<&'t TokenKind> {
        self.toks.get(self.pos + n).map(|t| &t.kind)
    }

    fn advance(&mut self) -> Option<&'t Token> {
        let t = self.toks.get(self.pos);
        self.pos += 1;
        t
    }

    /// True if the next token is the unprefixed name `kw`.
    fn at_keyword(&self, kw: &str) -> bool {
        matches!(self.peek_kind(), Some(TokenKind::Name(None, n)) if n == kw)
    }

    fn unexpected(&self, t: &Token) -> ExprError {
        if t.kind == TokenKind::At {
            return unsupported_axis("attribute ('@')");
        }
        ExprError::static_err(format!("Syntax error: unexpected '{}' at offset {}", t.kind.describe(), t.pos))
    }

    fn end_error(&self, what: &str) -> ExprError {
        ExprError::static_err(format!("Syntax error: the expression ends where {what} was expected"))
    }

    fn expect(&mut self, kind: &TokenKind, what: &str) -> Result<(), ExprError> {
        match self.advance() {
            Some(t) if t.kind == *kind => Ok(()),
            Some(t) => Err(ExprError::static_err(format!(
                "Syntax error: expected {what} but found '{}' at offset {}",
                t.kind.describe(),
                t.pos
            ))),
            None => Err(self.end_error(what)),
        }
    }

    /// `Expr ::= ExprSingle`. DFDL does not allow sequences built with commas.
    fn expr(&mut self) -> Result<Expr, ExprError> {
        let e = self.expr_single()?;
        if let Some(t) = self.peek().filter(|t| t.kind == TokenKind::Comma) {
            return Err(ExprError::static_err(format!(
                "Sequence expressions (',' at offset {}) are not supported in DFDL expressions",
                t.pos
            )));
        }
        Ok(e)
    }

    fn expr_single(&mut self) -> Result<Expr, ExprError> {
        if self.at_keyword("if") && self.peek_kind_at(1) == Some(&TokenKind::LParen) {
            return self.if_expr();
        }
        for kw in ["for", "some", "every", "let"] {
            if self.at_keyword(kw) && self.peek_kind_at(1) == Some(&TokenKind::Dollar) {
                return Err(ExprError::static_err(format!("'{kw}' expressions are not supported in DFDL expressions")));
            }
        }
        self.or_expr()
    }

    fn if_expr(&mut self) -> Result<Expr, ExprError> {
        self.advance(); // if
        self.expect(&TokenKind::LParen, "'('")?;
        let condition = self.expr()?;
        self.expect(&TokenKind::RParen, "')'")?;
        if !self.at_keyword("then") {
            return Err(match self.peek() {
                Some(t) => ExprError::static_err(format!(
                    "Syntax error: expected 'then' but found '{}' at offset {}",
                    t.kind.describe(),
                    t.pos
                )),
                None => self.end_error("'then'"),
            });
        }
        self.advance();
        let then_branch = self.expr_single()?;
        if !self.at_keyword("else") {
            return Err(match self.peek() {
                Some(t) => ExprError::static_err(format!(
                    "Syntax error: expected 'else' but found '{}' at offset {}",
                    t.kind.describe(),
                    t.pos
                )),
                None => self.end_error("'else'"),
            });
        }
        self.advance();
        let else_branch = self.expr_single()?;
        Ok(Expr::If {
            condition: Box::new(condition),
            then_branch: Box::new(then_branch),
            else_branch: Box::new(else_branch),
        })
    }

    fn or_expr(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.and_expr()?;
        while self.at_keyword("or") {
            self.advance();
            let right = self.and_expr()?;
            left = binary(BinaryOp::Or, left, right);
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.comparison_expr()?;
        while self.at_keyword("and") {
            self.advance();
            let right = self.comparison_expr()?;
            left = binary(BinaryOp::And, left, right);
        }
        Ok(left)
    }

    /// XPath's general comparisons, which DFDL does not have (spec 23.2).
    fn general_comparison(&self) -> Option<CompOp> {
        Some(match self.peek_kind()? {
            TokenKind::Eq => CompOp::Eq,
            TokenKind::Ne => CompOp::Ne,
            TokenKind::Lt => CompOp::Lt,
            TokenKind::Le => CompOp::Le,
            TokenKind::Gt => CompOp::Gt,
            TokenKind::Ge => CompOp::Ge,
            _ => return None,
        })
    }

    fn comparison_op(&self) -> Option<BinaryOp> {
        let op = match self.peek_kind()? {
            TokenKind::Name(None, n) => match n.as_str() {
                "eq" => BinaryOp::Value(CompOp::Eq),
                "ne" => BinaryOp::Value(CompOp::Ne),
                "lt" => BinaryOp::Value(CompOp::Lt),
                "le" => BinaryOp::Value(CompOp::Le),
                "gt" => BinaryOp::Value(CompOp::Gt),
                "ge" => BinaryOp::Value(CompOp::Ge),
                _ => return None,
            },
            _ => return None,
        };
        Some(op)
    }

    /// Comparisons are not associative: `a = b = c` is a syntax error.
    fn comparison_expr(&mut self) -> Result<Expr, ExprError> {
        let left = self.additive_expr()?;
        if let Some(c) = self.general_comparison() {
            return Err(ExprError::static_err(format!(
                "Unsupported operation '{}'; DFDL expressions compare values with '{}'",
                c.general_symbol(),
                c.value_keyword()
            )));
        }
        let Some(op) = self.comparison_op() else {
            self.reject_unsupported_operator()?;
            return Ok(left);
        };
        self.advance();
        let right = self.additive_expr()?;
        check_comparison(op, &left, &right)?;
        Ok(binary(op, left, right))
    }

    /// Gives a clear error for XPath operators that DFDL does not support.
    fn reject_unsupported_operator(&self) -> Result<(), ExprError> {
        let name = match self.peek_kind() {
            Some(TokenKind::Pipe) => "|",
            Some(TokenKind::Name(None, n)) => match n.as_str() {
                "is" | "to" | "union" | "intersect" | "except" | "instance" | "treat" | "castable" | "cast" => n,
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        Err(ExprError::static_err(format!("The operator '{name}' is not supported in DFDL expressions")))
    }

    fn additive_expr(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.multiplicative_expr()?;
        loop {
            let op = match self.peek_kind() {
                Some(TokenKind::Plus) => BinaryOp::Add,
                Some(TokenKind::Minus) => BinaryOp::Sub,
                _ => return Ok(left),
            };
            self.advance();
            let right = self.multiplicative_expr()?;
            check_arithmetic(op, &left, &right)?;
            left = binary(op, left, right);
        }
    }

    fn multiplicative_expr(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.unary_expr()?;
        loop {
            let op = match self.peek_kind() {
                Some(TokenKind::Star) => BinaryOp::Mul,
                Some(TokenKind::Name(None, n)) if n == "div" => BinaryOp::Div,
                Some(TokenKind::Name(None, n)) if n == "idiv" => BinaryOp::IDiv,
                Some(TokenKind::Name(None, n)) if n == "mod" => BinaryOp::Mod,
                _ => return Ok(left),
            };
            self.advance();
            let right = self.unary_expr()?;
            check_arithmetic(op, &left, &right)?;
            left = binary(op, left, right);
        }
    }

    fn unary_expr(&mut self) -> Result<Expr, ExprError> {
        let mut ops = Vec::new();
        loop {
            match self.peek_kind() {
                Some(TokenKind::Minus) => ops.push(UnaryOp::Minus),
                Some(TokenKind::Plus) => ops.push(UnaryOp::Plus),
                _ => break,
            }
            self.advance();
        }
        let mut e = self.path_expr()?;
        for op in ops.into_iter().rev() {
            if let Some(t) = e.static_type().filter(|t| !t.is_numeric()) {
                return Err(ExprError::static_err(format!(
                    "The unary '{}' operator requires a numeric operand, but '{e}' has type {t}",
                    if op == UnaryOp::Minus { "-" } else { "+" }
                )));
            }
            e = Expr::Unary { op, operand: Box::new(e) };
        }
        Ok(e)
    }

    /// True if the tokens at the current position start an axis step rather than a
    /// primary expression.
    fn at_step_start(&self) -> bool {
        match self.peek_kind() {
            Some(TokenKind::Dot | TokenKind::DotDot | TokenKind::At | TokenKind::Star) => true,
            Some(TokenKind::Name(prefix, local)) => match self.peek_kind_at(1) {
                Some(TokenKind::LParen) => prefix.is_none() && KIND_TESTS.contains(&local.as_str()),
                _ => true,
            },
            _ => false,
        }
    }

    fn path_expr(&mut self) -> Result<Expr, ExprError> {
        match self.peek_kind() {
            Some(TokenKind::Slash) => {
                self.advance();
                if !self.at_step_start() {
                    return Err(ExprError::static_err(
                        "A path consisting only of '/' is not supported in DFDL expressions",
                    ));
                }
                let steps = self.relative_steps()?;
                Ok(Expr::Path(Path { absolute: true, steps }))
            }
            Some(TokenKind::DoubleSlash) => Err(self.double_slash_error()),
            _ if self.at_step_start() => {
                let steps = self.relative_steps()?;
                Ok(Expr::Path(Path { absolute: false, steps }))
            }
            _ => {
                let mut e = self.primary_expr()?;
                while self.peek_kind() == Some(&TokenKind::LBracket) {
                    let predicate = self.predicate()?;
                    e = Expr::Filter { base: Box::new(e), predicate: Box::new(predicate) };
                }
                if let Some(t) = self.peek().filter(|t| matches!(t.kind, TokenKind::Slash | TokenKind::DoubleSlash)) {
                    return Err(ExprError::static_err(format!(
                        "Unable to parse the expression: path steps after '{e}' (offset {}) are not supported. \
                         A path must start with '/', '.', '..' or an element name",
                        t.pos
                    )));
                }
                Ok(e)
            }
        }
    }

    /// The error for `//`, which is short for the descendant-or-self axis. With a wildcard
    /// after it, the wildcard is the error that matters more.
    fn double_slash_error(&self) -> ExprError {
        match self.toks.get(self.pos + 1).map(|t| &t.kind) {
            Some(TokenKind::Star) => wildcard_error(),
            _ => unsupported_axis("descendant-or-self ('//')"),
        }
    }

    /// `StepExpr ("/" StepExpr)*`
    fn relative_steps(&mut self) -> Result<Vec<Step>, ExprError> {
        let mut steps = vec![self.step()?];
        loop {
            match self.peek_kind() {
                Some(TokenKind::Slash) => {
                    self.advance();
                    steps.push(self.step()?);
                }
                Some(TokenKind::DoubleSlash) => return Err(self.double_slash_error()),
                _ => return Ok(steps),
            }
        }
    }

    fn step(&mut self) -> Result<Step, ExprError> {
        let Some(tok) = self.advance() else {
            return Err(self.end_error("a path step"));
        };
        let (axis, test) = match &tok.kind {
            TokenKind::Dot => (Axis::SelfAxis, NodeTest::AnyNode),
            TokenKind::DotDot => (Axis::Parent, NodeTest::AnyNode),
            TokenKind::At => return Err(unsupported_axis("attribute ('@')")),
            TokenKind::Dollar => {
                return Err(ExprError::static_err(format!(
                    "Variables cannot be used as steps of path expressions (offset {})",
                    tok.pos
                )));
            }
            TokenKind::Star => return Err(wildcard_error()),
            TokenKind::Name(None, axis_name) if self.peek_kind() == Some(&TokenKind::ColonColon) => {
                self.advance();
                let axis = match axis_name.as_str() {
                    "child" => Axis::Child,
                    "self" => Axis::SelfAxis,
                    "parent" => Axis::Parent,
                    a if UNSUPPORTED_AXES.contains(&a) => return Err(unsupported_axis(&format!("'{a}'"))),
                    a => return Err(ExprError::static_err(format!("Syntax error: '{a}' is not an axis"))),
                };
                (axis, self.node_test()?)
            }
            TokenKind::Name(..) => {
                self.pos -= 1;
                (Axis::Child, self.node_test()?)
            }
            _ => return Err(self.unexpected(tok)),
        };
        let mut step = Step { axis, test, predicate: None };
        if self.peek_kind() == Some(&TokenKind::LBracket) {
            step.predicate = Some(Box::new(self.predicate()?));
            if self.peek_kind() == Some(&TokenKind::LBracket) {
                return Err(ExprError::static_err(format!("Only one predicate is allowed on the path step '{step}'")));
            }
        }
        Ok(step)
    }

    fn node_test(&mut self) -> Result<NodeTest, ExprError> {
        let Some(tok) = self.advance() else {
            return Err(self.end_error("a name"));
        };
        match &tok.kind {
            TokenKind::Name(None, kind) if self.peek_kind() == Some(&TokenKind::LParen) => {
                if kind == "node" && self.peek_kind_at(1) == Some(&TokenKind::RParen) {
                    self.pos += 2;
                    Ok(NodeTest::AnyNode)
                } else {
                    Err(ExprError::static_err(format!(
                        "Use of the kind test '{kind}()' is unsupported in DFDL expressions"
                    )))
                }
            }
            TokenKind::Name(prefix, local) => Ok(NodeTest::Name(self.name_test(prefix.as_deref(), local)?)),
            TokenKind::Star => Err(ExprError::static_err("Wildcards ('*') are not supported in DFDL path steps")),
            _ => Err(self.unexpected(tok)),
        }
    }

    fn name_test(&self, prefix: Option<&str>, local: &str) -> Result<NameTest, ExprError> {
        let scope = self.sctx.namespaces;
        let namespaces = match prefix {
            Some(p) => match scope.lookup(p) {
                Some(uri) => vec![uri.to_string()],
                None => {
                    return Err(ExprError::static_err(format!(
                        "The prefix '{p}' of the path step '{p}:{local}' is not bound to a namespace"
                    )));
                }
            },
            None => match (self.sctx.unqualified_path_step_policy, scope.default_ns()) {
                (UnqualifiedPathStepPolicy::NoNamespace, _) | (_, None) => vec![String::new()],
                (UnqualifiedPathStepPolicy::DefaultNamespace, Some(d)) => vec![d.to_string()],
                (UnqualifiedPathStepPolicy::PreferDefaultNamespace, Some(d)) => vec![d.to_string(), String::new()],
            },
        };
        Ok(NameTest { prefix: prefix.map(str::to_string), local: local.to_string(), namespaces })
    }

    /// `"[" Expr "]"`
    fn predicate(&mut self) -> Result<Expr, ExprError> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let e = self.expr()?;
        self.expect(&TokenKind::RBracket, "']'")?;
        if let Some(t) = e.static_type().filter(|t| !t.is_numeric()) {
            return Err(ExprError::static_err(format!(
                "Predicates may only index arrays with a number, but the predicate '[{e}]' has type {t}"
            )));
        }
        Ok(e)
    }

    fn primary_expr(&mut self) -> Result<Expr, ExprError> {
        let Some(tok) = self.advance() else {
            return Err(self.end_error("an operand"));
        };
        match &tok.kind {
            TokenKind::Integer(s) => BigInt::from_str(s)
                .map(|i| Expr::Literal(Value::Integer(i)))
                .map_err(|_| ExprError::static_err(format!("Invalid integer literal '{s}'"))),
            TokenKind::Decimal(s) => {
                let normalized = if s.starts_with('.') { format!("0{s}") } else { s.clone() };
                let normalized = normalized.strip_suffix('.').map(|n| format!("{n}.0")).unwrap_or(normalized);
                BigDecimal::from_str(&normalized)
                    .map(|d| Expr::Literal(Value::Decimal(d)))
                    .map_err(|_| ExprError::static_err(format!("Invalid decimal literal '{s}'")))
            }
            TokenKind::Double(s) => {
                let normalized = if s.starts_with('.') { format!("0{s}") } else { s.clone() };
                let normalized = normalized.replace(".e", ".0e").replace(".E", ".0E");
                f64::from_str(&normalized)
                    .map(|d| Expr::Literal(Value::Double(d)))
                    .map_err(|_| ExprError::static_err(format!("Invalid double literal '{s}'")))
            }
            TokenKind::Str(s) => Ok(Expr::Literal(Value::String(s.clone()))),
            TokenKind::Dollar => self.var_ref(),
            TokenKind::LParen => {
                if self.peek_kind() == Some(&TokenKind::RParen) {
                    return Err(ExprError::static_err("The empty sequence '()' is not supported in DFDL expressions"));
                }
                let e = self.expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(e)
            }
            TokenKind::Name(prefix, local) if self.peek_kind() == Some(&TokenKind::LParen) => {
                self.function_call(prefix.as_deref(), local)
            }
            _ => Err(self.unexpected(tok)),
        }
    }

    fn var_ref(&mut self) -> Result<Expr, ExprError> {
        let Some(tok) = self.advance() else {
            return Err(self.end_error("a variable name"));
        };
        let TokenKind::Name(prefix, local) = &tok.kind else {
            return Err(self.unexpected(tok));
        };
        let scope = self.sctx.namespaces;
        let (name, lexical) = match prefix {
            Some(p) => {
                let uri = scope.lookup(p).or_else(|| well_known_namespace(p)).ok_or_else(|| {
                    ExprError::static_err(format!(
                        "The prefix '{p}' of the variable '${p}:{local}' is not bound to a namespace"
                    ))
                })?;
                (QName::new(uri, local.as_str()), format!("{p}:{local}"))
            }
            None => (QName::new(scope.default_ns().unwrap_or(""), local.as_str()), local.clone()),
        };
        Ok(Expr::Variable(VarRef { name, lexical }))
    }

    fn function_call(&mut self, prefix: Option<&str>, local: &str) -> Result<Expr, ExprError> {
        let lexical = match prefix {
            Some(p) => format!("{p}:{local}"),
            None => local.to_string(),
        };
        if prefix.is_none() && KIND_TESTS.contains(&local) {
            return Err(ExprError::static_err(format!(
                "Use of the kind test '{local}()' is unsupported in DFDL expressions"
            )));
        }
        let uri = match prefix {
            None => ns::FN,
            Some(p) => self.sctx.namespaces.lookup(p).or_else(|| well_known_namespace(p)).ok_or_else(|| {
                ExprError::static_err(format!(
                    "The prefix '{p}' of the function '{lexical}' is not bound to a namespace"
                ))
            })?,
        };
        let mut name = QName::new(uri, local);
        // A name that is not a function of DFDL may name a function of the static context.
        // Without a prefix, it is in the default namespace.
        let mut user = None;
        let func = match Func::lookup(uri, local) {
            Some(f) => f,
            None => {
                if prefix.is_none() {
                    name = QName::new(self.sctx.namespaces.default_ns().unwrap_or(""), local);
                }
                let f = self.sctx.functions.get(&name);
                let f = f.ok_or_else(|| ExprError::static_err(format!("Unsupported function: {lexical}")))?;
                user = Some(UserFunction(f.clone()));
                Func::User
            }
        };

        self.expect(&TokenKind::LParen, "'('")?;
        let mut args = Vec::new();
        if self.peek_kind() == Some(&TokenKind::RParen) {
            self.advance();
        } else {
            loop {
                args.push(self.expr_single()?);
                match self.advance() {
                    Some(t) if t.kind == TokenKind::Comma => {}
                    Some(t) if t.kind == TokenKind::RParen => break,
                    Some(t) => {
                        return Err(ExprError::static_err(format!(
                            "Syntax error: expected ',' or ')' in the arguments of {lexical} but found '{}' at offset {}",
                            t.kind.describe(),
                            t.pos
                        )));
                    }
                    None => return Err(self.end_error(&format!("')' to close the call of {lexical}"))),
                }
            }
        }
        match &user {
            Some(u) => check_user_call(&lexical, u, &args)?,
            None => func.check_call(&lexical, &args)?,
        }
        let namespaces = (func == Func::Name).then(|| self.sctx.namespaces.clone());
        Ok(Expr::FunctionCall(FunctionCall { name, lexical, func, args, namespaces, user }))
    }
}

/// Static checks of a call of a function of the static context: the number of arguments.
/// Constant arguments are converted to the types of the parameters when the expression is
/// computed at compile time.
fn check_user_call(lexical: &str, f: &UserFunction, args: &[Expr]) -> Result<(), ExprError> {
    let n = f.0.parameters().len();
    if args.len() != n {
        return Err(ExprError::static_err(format!(
            "The function {lexical} requires {n} argument(s), but {}",
            crate::functions::given(args.len())
        )));
    }
    Ok(())
}

/// The standard namespaces of the prefixes that DFDL expressions use without declaring them.
fn well_known_namespace(prefix: &str) -> Option<&'static str> {
    Some(match prefix {
        "fn" => ns::FN,
        "xs" | "xsd" => ns::XSD,
        "dfdl" => ns::DFDL,
        "dfdlx" => ns::DFDLX,
        "math" => ns::MATH,
        "daf" => ns::DAF,
        _ => return None,
    })
}

fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary { op, left: Box::new(left), right: Box::new(right) }
}

/// Static check of arithmetic operands: an operand whose type is known must be numeric.
fn check_arithmetic(op: BinaryOp, left: &Expr, right: &Expr) -> Result<(), ExprError> {
    for (side, e) in [("left", left), ("right", right)] {
        if let Some(t) = e.static_type().filter(|t| !t.is_numeric()) {
            return Err(ExprError::static_err(format!(
                "The '{}' operator requires numeric operands, but the {side} operand '{e}' has type {t}",
                op.symbol()
            )));
        }
    }
    Ok(())
}

/// The groups of types that can be compared with each other.
pub(crate) fn comparable_class(t: PrimType) -> u8 {
    match t {
        t if t.is_numeric() => 0,
        PrimType::String | PrimType::AnyUri => 1,
        PrimType::Boolean => 2,
        PrimType::HexBinary => 3,
        PrimType::Date => 4,
        PrimType::Time => 5,
        PrimType::DateTime => 6,
        _ => 7,
    }
}

/// Static check of comparison operands whose types are both known.
fn check_comparison(op: BinaryOp, left: &Expr, right: &Expr) -> Result<(), ExprError> {
    if let (Some(l), Some(r)) = (left.static_type(), right.static_type()) {
        if comparable_class(l) != comparable_class(r) {
            return Err(ExprError::static_err(format!(
                "The '{}' operator cannot compare '{left}' of type {l} with '{right}' of type {r}",
                op.symbol()
            )));
        }
        let ordering = !matches!(op, BinaryOp::Value(CompOp::Eq | CompOp::Ne));
        if ordering && l == PrimType::HexBinary {
            return Err(ExprError::static_err(format!(
                "The '{}' operator cannot order values of type xs:hexBinary",
                op.symbol()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::ast::*;
    use crate::lexer::tokenize;
    use crate::*;
    use dfdl_core::NamespaceScope;

    fn scope() -> NamespaceScope {
        let mut s = NamespaceScope::new();
        s.bind("ex", "urn:ex");
        s
    }

    fn parse_with(text: &str, scope: &NamespaceScope, policy: UnqualifiedPathStepPolicy) -> Result<Expr, ExprError> {
        let functions = Functions::new();
        let sctx = StaticContext { namespaces: scope, unqualified_path_step_policy: policy, functions: &functions };
        super::parse(&tokenize(text)?, &sctx)
    }

    fn parse(text: &str) -> Result<Expr, ExprError> {
        parse_with(text, &scope(), UnqualifiedPathStepPolicy::default())
    }

    /// Parses and prints an expression, which shows how the parser grouped it.
    fn round_trip(text: &str) -> String {
        parse(text).unwrap().to_string()
    }

    #[test]
    fn precedence() {
        assert_eq!(round_trip("1 + 2 * 3"), "1 + 2 * 3");
        assert_eq!(round_trip("(1 + 2) * 3"), "(1 + 2) * 3");
        assert_eq!(round_trip("1 - (2 - 3)"), "1 - (2 - 3)");
        assert_eq!(round_trip("1 - 2 - 3"), "1 - 2 - 3");
        assert_eq!(round_trip("1 lt 2 and 3 eq 4 or 5 ge 6"), "1 lt 2 and 3 eq 4 or 5 ge 6");
        assert_eq!(round_trip("1 lt 2 and (3 eq 4 or 5 ge 6)"), "1 lt 2 and (3 eq 4 or 5 ge 6)");
        assert_eq!(round_trip("-2 * -(3 + 1)"), "-2 * -(3 + 1)");
        assert_eq!(round_trip("10 idiv 3 mod 2 div 1"), "10 idiv 3 mod 2 div 1");
        assert_eq!(round_trip("if (1 eq 1) then 'a' else 'b'"), "if (1 eq 1) then 'a' else 'b'");
        assert_eq!(round_trip("if(fn:true())then 1 else 2"), "if (fn:true()) then 1 else 2");
    }

    #[test]
    fn grouping_in_the_tree() {
        let Expr::Binary { op, left, .. } = parse("1 + 2 * 3 - 4").unwrap() else { panic!() };
        assert_eq!(op, BinaryOp::Sub);
        let Expr::Binary { op: inner, .. } = *left else { panic!() };
        assert_eq!(inner, BinaryOp::Add);
    }

    #[test]
    fn paths() {
        assert_eq!(round_trip("../ex:a[2]/ex:b"), "../ex:a[2]/ex:b");
        assert_eq!(round_trip("/ex:root/ex:len"), "/ex:root/ex:len");
        assert_eq!(round_trip("child::ex:a/self::ex:a/parent::ex:p"), "ex:a/self::ex:a/parent::ex:p");
        assert_eq!(round_trip("./ex:a"), "./ex:a");
        assert_eq!(round_trip(".."), "..");
        assert_eq!(round_trip("."), ".");
        let Expr::Path(p) = parse("../ex:a").unwrap() else { panic!() };
        assert!(!p.absolute);
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[0].axis, Axis::Parent);
        let NodeTest::Name(n) = &p.steps[1].test else { panic!() };
        assert_eq!(n.namespaces, vec!["urn:ex".to_string()]);
        assert_eq!(n.local, "a");
    }

    #[test]
    fn keywords_can_be_element_names() {
        assert_eq!(round_trip("div div mod"), "div div mod");
        assert_eq!(round_trip("../if"), "../if");
    }

    #[test]
    fn unqualified_step_policies() {
        let mut s = scope();
        let names = |e: Expr| {
            let Expr::Path(p) = e else { panic!() };
            let NodeTest::Name(n) = &p.steps[0].test else { panic!() };
            n.namespaces.clone()
        };
        let no_default = names(parse_with("a", &s, UnqualifiedPathStepPolicy::PreferDefaultNamespace).unwrap());
        assert_eq!(no_default, vec![String::new()]);
        s.bind("", "urn:default");
        let prefer = names(parse_with("a", &s, UnqualifiedPathStepPolicy::PreferDefaultNamespace).unwrap());
        assert_eq!(prefer, vec!["urn:default".to_string(), String::new()]);
        let default = names(parse_with("a", &s, UnqualifiedPathStepPolicy::DefaultNamespace).unwrap());
        assert_eq!(default, vec!["urn:default".to_string()]);
        let none = names(parse_with("a", &s, UnqualifiedPathStepPolicy::NoNamespace).unwrap());
        assert_eq!(none, vec![String::new()]);
    }

    #[test]
    fn names_resolve() {
        let Expr::Variable(v) = parse("$ex:v").unwrap() else { panic!() };
        assert_eq!(v.name, QName::new("urn:ex", "v"));
        let Expr::Variable(v) = parse("$dfdl:encoding").unwrap() else { panic!() };
        assert_eq!(v.name, QName::new(dfdl_core::qname::ns::DFDL, "encoding"));
        let Expr::FunctionCall(c) = parse("concat('a', 'b')").unwrap() else { panic!() };
        assert_eq!(c.func, Func::Concat);
        assert_eq!(c.name, QName::new(dfdl_core::qname::ns::FN, "concat"));
        let mut s = scope();
        s.bind("tst", dfdl_core::qname::ns::FN);
        let Expr::FunctionCall(c) = parse_with("tst:round(1.5)", &s, Default::default()).unwrap() else { panic!() };
        assert_eq!(c.func, Func::Round);
        let Expr::FunctionCall(c) = parse("xs:unsignedByte('1')").unwrap() else { panic!() };
        assert_eq!(c.func, Func::XsConstructor(PrimType::UnsignedByte));
    }

    #[test]
    fn literals() {
        assert_eq!(parse("42").unwrap(), Expr::Literal(Value::int(42)));
        assert_eq!(parse("1.5").unwrap(), Expr::Literal(Value::Decimal("1.5".parse().unwrap())));
        assert_eq!(parse(".5").unwrap(), Expr::Literal(Value::Decimal("0.5".parse().unwrap())));
        assert_eq!(parse("1e3").unwrap(), Expr::Literal(Value::Double(1000.0)));
        assert_eq!(parse("'it''s'").unwrap(), Expr::Literal(Value::String("it's".into())));
    }

    #[test]
    fn static_errors() {
        let cases = [
            "",
            "1 +",
            "(1",
            "1 2",
            "theUnknownPrefix:x",
            "$nope:v",
            "nope:f(1)",
            "dfdl:notAFunction(1, 2, 3)",
            "fn:count()",
            "fn:concat('a')",
            "dfdl:testBit(1)",
            "dfdl:setBits(0, 0, 1, 0, 0, 0)",
            "//ex:a",
            "ancestor::ex:a",
            "following-sibling::ex:c3",
            "@nil",
            "ex:a/*",
            "ex:a/text()",
            "1, 2",
            "2.0 + 'cant add this'",
            "'a' eq 1",
            "-'a'",
            "ex:a[ex:b = 'four']",
            "ex:a[1][1]",
            "a | b",
            "1 = 2 = 3",
            "fn:floor('x')",
            "dfdl:int(dfdl:hexBinary(127))",
            "dfdl:testBit(5, 0)",
            "dfdl:valueLength(., 'wrong')",
            "fn:exists(.)",
            "fn:count(..)",
            "dfdlx:bitAnd(xs:long(1), xs:unsignedLong(1))",
            "dfdlx:leftShift(xs:integer(1), 1)",
            "fn:year-from-date(xs:time('10:00:00'))",
            "fn:contains('test', 'est', 'collation')",
            "if (1) then 2",
            "()",
        ];
        for c in cases {
            match parse(c) {
                Ok(e) => panic!("'{c}' parsed as {e:?}"),
                Err(e) => assert_eq!(e.kind, ExprErrorKind::Static, "'{c}': {}", e.message),
            }
        }
    }

    #[test]
    fn error_messages_name_the_problem() {
        let e = parse("2.0 + 'cant add this'").unwrap_err();
        assert!(
            e.message.contains("'+'") && e.message.contains("numeric") && e.message.contains("xs:string"),
            "{}",
            e.message
        );
        let e = parse("dfdl:testBit(1)").unwrap_err();
        assert!(e.message.contains("dfdl:testBit") && e.message.contains("requires 2 argument"), "{}", e.message);
        let e = parse("dfdl:notAFunction(1)").unwrap_err();
        assert!(e.message.contains("Unsupported function: dfdl:notAFunction"), "{}", e.message);
        let e = parse("theUnknownPrefix:x").unwrap_err();
        assert!(e.message.contains("theUnknownPrefix"), "{}", e.message);
    }
}
