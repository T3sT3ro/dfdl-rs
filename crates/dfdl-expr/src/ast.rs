//! The abstract syntax tree of DFDL expressions.
//!
//! The parser resolves every name while it builds the tree: path steps keep the set of
//! namespaces that they match, variables and functions keep their expanded [`QName`], and
//! each function call names the library function ([`Func`]) that implements it. A code
//! generator can therefore translate the tree without a namespace scope.
//!
//! [`Expr`] implements [`fmt::Display`], which prints the expression in XPath syntax with
//! the prefixes that the author wrote. Error messages use this form.

use dfdl_core::ports::Function;
use dfdl_core::{NamespaceScope, PrimType, QName, Value};
use std::fmt;
use std::sync::Arc;

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A string or numeric literal. Integer literals are [`Value::Integer`], decimal
    /// literals are [`Value::Decimal`], literals with an exponent are [`Value::Double`]
    /// and string literals are [`Value::String`].
    Literal(Value),
    /// A variable reference such as `$ex:v`.
    Variable(VarRef),
    /// A path such as `../ex:a[2]/ex:b` or `/ex:root/ex:len`.
    Path(Path),
    /// A primary expression followed by a predicate, such as `(../ex:a)[2]`.
    Filter { base: Box<Expr>, predicate: Box<Expr> },
    /// A call of a built-in function or constructor, or of a function of the
    /// [`StaticContext`](crate::StaticContext).
    FunctionCall(FunctionCall),
    /// Unary `-` or `+`.
    Unary { op: UnaryOp, operand: Box<Expr> },
    /// A binary operator: `or`, `and`, a comparison or an arithmetic operator.
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr> },
    /// `if (condition) then a else b`.
    If { condition: Box<Expr>, then_branch: Box<Expr>, else_branch: Box<Expr> },
}

/// A reference to a DFDL variable.
#[derive(Clone, Debug, PartialEq)]
pub struct VarRef {
    /// The expanded name of the variable.
    pub name: QName,
    /// The name as written, without the `$`.
    pub lexical: String,
}

/// A path expression: a sequence of steps that starts at the root or at the current element.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// True for paths that start with `/`. The first step of an absolute path is applied to
    /// the document node, whose only child is the root element.
    pub absolute: bool,
    /// The steps. An absolute path has at least one step.
    pub steps: Vec<Step>,
}

/// One step of a path, such as `ex:a`, `..`, `.` or `child::ex:a[2]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub axis: Axis,
    pub test: NodeTest,
    /// An optional predicate. DFDL only allows numeric predicates, which select the
    /// element at a 1-based position of an array.
    pub predicate: Option<Box<Expr>>,
}

/// The axes that DFDL supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// `child::`, the default axis of a step.
    Child,
    /// `self::`, also used by the abbreviation `.`.
    SelfAxis,
    /// `parent::`, also used by the abbreviation `..`.
    Parent,
}

/// What a step matches.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeTest {
    /// Any element: the test of `.`, `..` and `node()`.
    AnyNode,
    /// Elements with a given name.
    Name(NameTest),
}

/// A name test of a path step, with its namespace already resolved.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NameTest {
    /// The prefix as written, if any. It is only used to print the step.
    pub prefix: Option<String>,
    pub local: String,
    /// The namespaces that an element may have to match the test. The empty string stands
    /// for "no namespace". For a prefixed name there is exactly one entry. For an unprefixed
    /// name the entries depend on the [`crate::UnqualifiedPathStepPolicy`].
    pub namespaces: Vec<String>,
}

impl NameTest {
    /// True if an element with this expanded name matches the test.
    pub fn matches(&self, name: &QName) -> bool {
        self.local == name.local && self.namespaces.contains(&name.ns)
    }

    /// The preferred expanded name: the first acceptable namespace with the local name.
    pub fn qname(&self) -> QName {
        QName::new(self.namespaces.first().cloned().unwrap_or_default(), self.local.clone())
    }
}

/// A call of a function.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionCall {
    /// The expanded name of the function.
    pub name: QName,
    /// The name as written, such as `fn:concat` or `concat`.
    pub lexical: String,
    /// The library function that implements the call.
    pub func: Func,
    pub args: Vec<Expr>,
    /// The namespace bindings in scope, kept only for functions that need them at run time
    /// (`fn:name`, which prints prefixed names).
    pub namespaces: Option<NamespaceScope>,
    /// The function that implements a call of [`Func::User`].
    pub user: Option<UserFunction>,
}

/// A function of the [`StaticContext`](crate::StaticContext), which is not part of DFDL.
#[derive(Clone)]
pub struct UserFunction(pub Arc<dyn Function>);

impl fmt::Debug for UserFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UserFunction({})", self.0.name())
    }
}

impl PartialEq for UserFunction {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Minus,
    Plus,
}

/// The comparison operators. They are shared by general comparisons (`=`, `<`, ...) and
/// value comparisons (`eq`, `lt`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CompOp {
    /// The symbol of the XPath general comparison, such as `<=`, which DFDL does not have.
    pub fn general_symbol(self) -> &'static str {
        match self {
            CompOp::Eq => "=",
            CompOp::Ne => "!=",
            CompOp::Lt => "<",
            CompOp::Le => "<=",
            CompOp::Gt => ">",
            CompOp::Ge => ">=",
        }
    }

    /// The keyword of the value comparison, such as `le`.
    pub fn value_keyword(self) -> &'static str {
        match self {
            CompOp::Eq => "eq",
            CompOp::Ne => "ne",
            CompOp::Lt => "lt",
            CompOp::Le => "le",
            CompOp::Gt => "gt",
            CompOp::Ge => "ge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    Or,
    And,
    /// A value comparison (`eq`, `ne`, `lt`, `le`, `gt`, `ge`) of two single values.
    Value(CompOp),
    Add,
    Sub,
    Mul,
    /// `div`. The quotient of two integers is a decimal.
    Div,
    /// `idiv`: integer division that truncates toward zero.
    IDiv,
    /// `mod`: the remainder of a truncating division.
    Mod,
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Or => "or",
            BinaryOp::And => "and",
            BinaryOp::Value(c) => c.value_keyword(),
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "div",
            BinaryOp::IDiv => "idiv",
            BinaryOp::Mod => "mod",
        }
    }

    pub fn is_arithmetic(self) -> bool {
        matches!(self, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::IDiv | BinaryOp::Mod)
    }

    pub fn is_comparison(self) -> bool {
        matches!(self, BinaryOp::Value(_))
    }

    /// Binding strength, used to print the minimum number of parentheses.
    fn precedence(self) -> u8 {
        match self {
            BinaryOp::Or => 1,
            BinaryOp::And => 2,
            BinaryOp::Value(_) => 3,
            BinaryOp::Add | BinaryOp::Sub => 4,
            BinaryOp::Mul | BinaryOp::Div | BinaryOp::IDiv | BinaryOp::Mod => 5,
        }
    }
}

/// The built-in functions. [`FunctionCall::func`] names the function of a call.
///
/// The comment on each variant gives the name in the usual prefix: `fn` for the XPath
/// function namespace, `xs` for XML Schema, `dfdl` and `dfdlx` for DFDL and its Daffodil
/// extensions, and `math` for the XPath math namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Func {
    /// `xs:string(x)`, `xs:int(x)` and the other constructors of XSD types. `xs:dateTime`
    /// also accepts two arguments (a date and a time).
    XsConstructor(PrimType),
    /// `dfdl:byte('x7F')` and the other DFDL constructors (spec 18.5.4), which also accept
    /// hexadecimal (`'xFF'`) and binary (`'b0101'`) strings. `dfdl:hexBinary(n)` converts
    /// an integer to its big-endian two's complement bytes.
    DfdlConstructor(PrimType),

    /// `fn:true()`
    True,
    /// `fn:false()`
    False,
    /// `fn:not(x)`
    Not,
    /// `fn:boolean(x)`
    Boolean,

    /// `fn:abs(x)`
    Abs,
    /// `fn:ceiling(x)`
    Ceiling,
    /// `fn:floor(x)`
    Floor,
    /// `fn:round(x)`: rounds half toward positive infinity.
    Round,
    /// `fn:round-half-to-even(x, precision?)`
    RoundHalfToEven,

    /// `fn:concat(a, b, ...)` with two or more arguments.
    Concat,
    /// `fn:substring(s, start, length?)`
    Substring,
    /// `fn:string-length(s)`
    StringLength,
    /// `fn:upper-case(s)`
    UpperCase,
    /// `fn:lower-case(s)`
    LowerCase,
    /// `fn:contains(s, t)`
    Contains,
    /// `fn:starts-with(s, t)`
    StartsWith,
    /// `fn:ends-with(s, t)`
    EndsWith,
    /// `fn:substring-before(s, t)`
    SubstringBefore,
    /// `fn:substring-after(s, t)`
    SubstringAfter,
    /// `fn:string(x?)`
    String,
    /// `fn:data(x)`
    Data,

    /// `fn:year-from-dateTime(x)`
    YearFromDateTime,
    /// `fn:month-from-dateTime(x)`
    MonthFromDateTime,
    /// `fn:day-from-dateTime(x)`
    DayFromDateTime,
    /// `fn:hours-from-dateTime(x)`
    HoursFromDateTime,
    /// `fn:minutes-from-dateTime(x)`
    MinutesFromDateTime,
    /// `fn:seconds-from-dateTime(x)`
    SecondsFromDateTime,
    /// `fn:year-from-date(x)`
    YearFromDate,
    /// `fn:month-from-date(x)`
    MonthFromDate,
    /// `fn:day-from-date(x)`
    DayFromDate,
    /// `fn:hours-from-time(x)`
    HoursFromTime,
    /// `fn:minutes-from-time(x)`
    MinutesFromTime,
    /// `fn:seconds-from-time(x)`
    SecondsFromTime,
    /// `fn:dateTime(date, time)`
    DateTime,

    /// `fn:empty(x)`
    Empty,
    /// `fn:exists(x)`
    Exists,
    /// `fn:exactly-one(x)`
    ExactlyOne,
    /// `fn:count(x)`
    Count,

    /// `fn:local-name(node?)`
    LocalName,
    /// `fn:name(node?)`
    Name,
    /// `fn:namespace-uri(node?)`
    NamespaceUri,
    /// `fn:nilled(node)`
    Nilled,

    /// `fn:error(code?, description?, object?)`
    Error,
    /// `dfdlx:trace(value, label)` (also `fn:trace` and `daf:trace`): returns the value and
    /// reports it through [`crate::Context::trace`].
    Trace,

    /// `dfdl:occursIndex()`
    OccursIndex,
    /// `dfdlx:lookAhead(offset, bitSize)`: the unsigned integer in the `bitSize` bits that
    /// start `offset` bits after the current position. The position does not change.
    LookAhead,
    /// `dfdlx:currentPosition(units)`: the 1-based position of the parser or unparser in
    /// 'bits' or 'bytes'.
    CurrentPosition,
    /// `dfdl:valueLength(node, units)`
    ValueLength,
    /// `dfdl:contentLength(node, units)`
    ContentLength,
    /// `dfdl:checkConstraints(node)`
    CheckConstraints,
    /// `dfdl:checkRangeInclusive(node, low, high)`
    CheckRangeInclusive,
    /// `dfdl:checkRangeExclusive(node, low, high)`
    CheckRangeExclusive,
    /// `dfdl:testBit(byte, position)`: the position is 1 to 8, and 1 is the least
    /// significant bit.
    TestBit,
    /// `dfdl:setBits(b1, ..., b8)`: the first argument is the least significant bit.
    SetBits,
    /// `dfdl:decodeDFDLEntities(s)`
    DecodeDfdlEntities,
    /// `dfdl:encodeDFDLEntities(s)`
    EncodeDfdlEntities,
    /// `dfdl:containsDFDLEntities(s)`
    ContainsDfdlEntities,
    /// `dfdl:timeZoneFromDateTime(x)`
    TimeZoneFromDateTime,
    /// `dfdl:timeZoneFromDate(x)`
    TimeZoneFromDate,
    /// `dfdl:timeZoneFromTime(x)`
    TimeZoneFromTime,

    /// `dfdlx:leftShift(value, count)`
    LeftShift,
    /// `dfdlx:rightShift(value, count)`
    RightShift,
    /// `dfdlx:bitAnd(a, b)`
    BitAnd,
    /// `dfdlx:bitOr(a, b)`
    BitOr,
    /// `dfdlx:bitXor(a, b)`
    BitXor,
    /// `dfdlx:bitNot(a)`
    BitNot,
    /// `dfdlx:doubleFromRawLong(n)`
    DoubleFromRawLong,
    /// `dfdlx:doubleToRawLong(d)`
    DoubleToRawLong,

    /// `math:pow(x, y)`
    Pow,
    /// `math:pi()`
    Pi,

    /// A function of the [`StaticContext`](crate::StaticContext), such as a user-defined
    /// function of Daffodil. [`FunctionCall::user`] holds it.
    User,
}

impl Expr {
    /// Calls `f` on this expression and on every subexpression, parents before children.
    /// Predicates of path steps are visited too.
    pub fn walk(&self, f: &mut dyn FnMut(&Expr)) {
        f(self);
        match self {
            Expr::Literal(_) | Expr::Variable(_) => {}
            Expr::Path(p) => {
                for s in &p.steps {
                    if let Some(pred) = &s.predicate {
                        pred.walk(f);
                    }
                }
            }
            Expr::Filter { base, predicate } => {
                base.walk(f);
                predicate.walk(f);
            }
            Expr::FunctionCall(c) => {
                for a in &c.args {
                    a.walk(f);
                }
            }
            Expr::Unary { operand, .. } => operand.walk(f),
            Expr::Binary { left, right, .. } => {
                left.walk(f);
                right.walk(f);
            }
            Expr::If { condition, then_branch, else_branch } => {
                condition.walk(f);
                then_branch.walk(f);
                else_branch.walk(f);
            }
        }
    }

    /// True if the value of the expression does not depend on the infoset, on variables or
    /// on the runtime state, so that it can be computed at compile time.
    pub fn is_constant(&self) -> bool {
        let mut constant = true;
        self.walk(&mut |e| match e {
            Expr::Path(_) | Expr::Variable(_) => constant = false,
            Expr::FunctionCall(c) if c.func.depends_on_runtime(c.args.len()) => constant = false,
            _ => {}
        });
        constant
    }

    /// The type of the value of the expression, if it is known without evaluating it.
    ///
    /// Paths and variables have no static type here, because this crate has no access to
    /// the schema. Integer literals have the type `xs:integer`.
    pub fn static_type(&self) -> Option<PrimType> {
        match self {
            Expr::Literal(v) => Some(v.prim_type()),
            Expr::Variable(_) | Expr::Path(_) => None,
            Expr::Filter { base, .. } => base.static_type(),
            Expr::FunctionCall(FunctionCall { user: Some(u), .. }) => Some(u.0.result()),
            Expr::FunctionCall(c) => {
                let arg_types: Vec<Option<PrimType>> = c.args.iter().map(Expr::static_type).collect();
                c.func.result_type(&arg_types)
            }
            Expr::Unary { operand, .. } => operand.static_type().filter(|t| t.is_numeric()),
            Expr::Binary { op, left, right } => match op {
                BinaryOp::Or | BinaryOp::And | BinaryOp::Value(_) => Some(PrimType::Boolean),
                BinaryOp::IDiv => Some(PrimType::Integer),
                _ => {
                    let (l, r) = (left.static_type()?, right.static_type()?);
                    if !l.is_numeric() || !r.is_numeric() {
                        return None;
                    }
                    let promoted = promote_numeric(l, r);
                    if *op == BinaryOp::Div && promoted == PrimType::Integer {
                        Some(PrimType::Decimal)
                    } else {
                        Some(promoted)
                    }
                }
            },
            Expr::If { then_branch, else_branch, .. } => {
                let (t, e) = (then_branch.static_type()?, else_branch.static_type()?);
                if t == e { Some(t) } else { None }
            }
        }
    }
}

/// The common type of two numeric types for arithmetic (spec 18.3, XPath B.1):
/// integer types promote to decimal, decimal to float, and float to double.
/// Two integer types give `xs:integer`.
pub fn promote_numeric(a: PrimType, b: PrimType) -> PrimType {
    fn rank(t: PrimType) -> u8 {
        match t {
            PrimType::Double => 3,
            PrimType::Float => 2,
            PrimType::Decimal => 1,
            _ => 0,
        }
    }
    match rank(a).max(rank(b)) {
        3 => PrimType::Double,
        2 => PrimType::Float,
        1 => PrimType::Decimal,
        _ => PrimType::Integer,
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_expr(self, f, 0)
    }
}

/// Writes an expression, adding parentheses if its precedence is lower than `min_prec`.
fn write_expr(e: &Expr, f: &mut fmt::Formatter<'_>, min_prec: u8) -> fmt::Result {
    match e {
        Expr::Literal(v) => write_literal(v, f),
        Expr::Variable(v) => write!(f, "${}", v.lexical),
        Expr::Path(p) => write!(f, "{p}"),
        Expr::Filter { base, predicate } => {
            if matches!(**base, Expr::Literal(_) | Expr::Variable(_) | Expr::FunctionCall(_)) {
                write!(f, "{base}[{predicate}]")
            } else {
                write!(f, "({base})[{predicate}]")
            }
        }
        Expr::FunctionCall(c) => {
            write!(f, "{}(", c.lexical)?;
            for (i, a) in c.args.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{a}")?;
            }
            f.write_str(")")
        }
        Expr::Unary { op, operand } => {
            f.write_str(if *op == UnaryOp::Minus { "-" } else { "+" })?;
            write_expr(operand, f, 6)
        }
        Expr::Binary { op, left, right } => {
            let prec = op.precedence();
            let paren = prec < min_prec;
            if paren {
                f.write_str("(")?;
            }
            write_expr(left, f, prec)?;
            write!(f, " {} ", op.symbol())?;
            // Operators are left-associative, so the right operand needs parentheses when it
            // has the same precedence.
            write_expr(right, f, prec + 1)?;
            if paren {
                f.write_str(")")?;
            }
            Ok(())
        }
        Expr::If { condition, then_branch, else_branch } => {
            let paren = min_prec > 0;
            if paren {
                f.write_str("(")?;
            }
            write!(f, "if ({condition}) then {then_branch} else {else_branch}")?;
            if paren {
                f.write_str(")")?;
            }
            Ok(())
        }
    }
}

fn write_literal(v: &Value, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match v {
        Value::String(s) => write!(f, "'{}'", s.replace('\'', "''")),
        Value::Double(d) => {
            if d.is_finite() {
                write!(f, "{d:e}")
            } else {
                write!(f, "xs:double('{v}')")
            }
        }
        other => write!(f, "{other}"),
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.steps.iter().enumerate() {
            if i > 0 || self.absolute {
                f.write_str("/")?;
            }
            write!(f, "{s}")?;
        }
        if self.steps.is_empty() {
            f.write_str(if self.absolute { "/" } else { "." })?;
        }
        Ok(())
    }
}

impl Step {
    /// The step as error messages print it. Like Daffodil, a child step whose name has no
    /// prefix and can be in no namespace is printed as `{}name`.
    pub fn message_name(&self) -> String {
        match (&self.axis, &self.test) {
            (Axis::Child, NodeTest::Name(n)) if n.prefix.is_none() && n.namespaces.iter().any(String::is_empty) => {
                match &self.predicate {
                    Some(p) => format!("{{}}{}[{p}]", n.local),
                    None => format!("{{}}{}", n.local),
                }
            }
            _ => self.to_string(),
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.axis, &self.test) {
            (Axis::SelfAxis, NodeTest::AnyNode) => f.write_str(".")?,
            (Axis::Parent, NodeTest::AnyNode) => f.write_str("..")?,
            (Axis::Child, NodeTest::AnyNode) => f.write_str("node()")?,
            (Axis::Child, NodeTest::Name(n)) => write!(f, "{n}")?,
            (Axis::SelfAxis, NodeTest::Name(n)) => write!(f, "self::{n}")?,
            (Axis::Parent, NodeTest::Name(n)) => write!(f, "parent::{n}")?,
        }
        if let Some(p) = &self.predicate {
            write!(f, "[{p}]")?;
        }
        Ok(())
    }
}

impl fmt::Display for NameTest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.prefix {
            Some(p) => write!(f, "{p}:{}", self.local),
            None => f.write_str(&self.local),
        }
    }
}
