//! Evaluation of expressions against a [`Context`].
//!
//! Intermediate results are sequences of items, where an item is an element node or an
//! atomic value. Paths follow the DFDL rules rather than plain XPath: a path that matches
//! no element is an error, except where the expression tests for the existence of
//! elements (`fn:exists`, `fn:empty`, `fn:count`, `fn:not` and similar functions).
//!
//! Predicates are evaluated relative to the current element of the expression, not
//! relative to each candidate element. This is what Daffodil does, and it makes
//! `../ex:arr[../ex:idx]` select by the value of the `idx` element next to the current
//! element.

use crate::ast::*;
use crate::{Context, ExprError, functions, ops};
use dfdl_core::props::LengthUnits;
use dfdl_core::{PrimType, QName, Value};
use num_traits::{ToPrimitive, Zero};

/// An item of a sequence: an element or an atomic value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item<N> {
    Node(N),
    Atomic(Value),
}

pub(crate) type Seq<N> = Vec<Item<N>>;

/// What happens when a path matches no element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmptyPaths {
    /// The path gives an empty sequence.
    Allowed,
    /// The path is an error that names the path.
    Error,
}

pub(crate) struct Evaluator<'c, C: Context> {
    pub ctx: &'c C,
}

impl<'c, C: Context> Evaluator<'c, C> {
    pub fn eval(&self, e: &Expr, empty: EmptyPaths) -> Result<Seq<C::Node>, ExprError> {
        match e {
            Expr::Literal(v) => Ok(vec![Item::Atomic(v.clone())]),
            Expr::Variable(v) => Ok(vec![Item::Atomic(self.ctx.variable(&v.name)?)]),
            Expr::Path(p) => Ok(self.eval_path(p, empty)?.into_iter().map(Item::Node).collect()),
            Expr::Filter { base, predicate } => {
                let items = self.eval(base, empty)?;
                let index = self.eval_index(predicate)?;
                match position(&index, items.len()) {
                    Some(i) => Ok(vec![items[i].clone()]),
                    None if empty == EmptyPaths::Allowed => Ok(Vec::new()),
                    None => Err(ExprError::dynamic(format!(
                        "The index {index} is out of range for '{base}', which has {} items",
                        items.len()
                    ))),
                }
            }
            Expr::FunctionCall(c) => functions::call(self, c, empty),
            Expr::Unary { op, operand } => match self.optional_atomic(operand)? {
                Some(v) => Ok(vec![Item::Atomic(ops::unary(*op, &v)?)]),
                None => Ok(Vec::new()),
            },
            Expr::Binary { op, left, right } => self.eval_binary(*op, left, right),
            Expr::If { condition, then_branch, else_branch } => {
                if self.ebv_of(condition)? {
                    self.eval(then_branch, empty)
                } else {
                    self.eval(else_branch, empty)
                }
            }
        }
    }

    fn eval_binary(&self, op: BinaryOp, left: &Expr, right: &Expr) -> Result<Seq<C::Node>, ExprError> {
        let atomic = |v: Value| Ok(vec![Item::Atomic(v)]);
        match op {
            // DFDL requires lazy evaluation from left to right.
            BinaryOp::Or => atomic(Value::Boolean(self.ebv_of(left)? || self.ebv_of(right)?)),
            BinaryOp::And => atomic(Value::Boolean(self.ebv_of(left)? && self.ebv_of(right)?)),
            BinaryOp::General(c) => {
                let l = self.atomize(self.eval(left, EmptyPaths::Error)?)?;
                let r = self.atomize(self.eval(right, EmptyPaths::Error)?)?;
                for a in &l {
                    for b in &r {
                        if ops::compare(c, a, b)? {
                            return atomic(Value::Boolean(true));
                        }
                    }
                }
                atomic(Value::Boolean(false))
            }
            BinaryOp::Value(c) => match (self.optional_atomic(left)?, self.optional_atomic(right)?) {
                (Some(a), Some(b)) => atomic(Value::Boolean(ops::compare(c, &a, &b)?)),
                _ => Ok(Vec::new()),
            },
            _ => match (self.optional_atomic(left)?, self.optional_atomic(right)?) {
                (Some(a), Some(b)) => atomic(ops::arithmetic(op, &a, &b)?),
                _ => Ok(Vec::new()),
            },
        }
    }

    /// The current element, which relative paths and the zero-argument forms of some
    /// functions use.
    pub fn context_node(&self, what: &dyn std::fmt::Display) -> Result<C::Node, ExprError> {
        self.ctx
            .current()
            .ok_or_else(|| ExprError::dynamic(format!("'{what}' needs a current element, but there is none")))
    }

    fn eval_path(&self, p: &Path, empty: EmptyPaths) -> Result<Vec<C::Node>, ExprError> {
        // `None` stands for the document node, the parent of the root element.
        let mut current: Vec<Option<C::Node>> = if p.absolute {
            if self.ctx.root().is_none() {
                return Err(ExprError::dynamic(format!("The path '{p}' cannot be evaluated: there is no infoset")));
            }
            vec![None]
        } else {
            vec![Some(self.context_node(p)?)]
        };
        for step in &p.steps {
            let index = match &step.predicate {
                Some(pred) => Some(self.eval_index(pred)?),
                None => None,
            };
            let mut next: Vec<C::Node> = Vec::new();
            let mut out_of_range: Option<usize> = None;
            for &c in &current {
                let candidates = self.axis(c, step);
                let selected = match &index {
                    None => candidates,
                    Some(idx) => match position(idx, candidates.len()) {
                        Some(i) => vec![candidates[i]],
                        None => {
                            out_of_range = Some(candidates.len());
                            Vec::new()
                        }
                    },
                };
                for n in selected {
                    if !next.contains(&n) {
                        next.push(n);
                    }
                }
            }
            if next.is_empty() {
                if empty == EmptyPaths::Allowed {
                    return Ok(Vec::new());
                }
                return Err(match (out_of_range, &index) {
                    (Some(len), Some(idx)) => {
                        let name = match &step.test {
                            NodeTest::Name(n) => n.to_string(),
                            NodeTest::AnyNode => step.to_string(),
                        };
                        ExprError::runtime_sde(format!(
                            "Expression Evaluation Error: Value {idx} is out of range for the '{name}' array \
                             with length {len} (in the path '{p}')"
                        ))
                    }
                    // Spec appendix B: a path to an element that does not exist is a schema
                    // definition error; fn:exists and fn:empty test for existence instead.
                    _ => ExprError::runtime_sde(format!(
                        "Expression Evaluation Error: Child element {} does not exist (in the path '{p}')",
                        step.message_name()
                    )),
                });
            }
            current = next.into_iter().map(Some).collect();
        }
        Ok(current.into_iter().flatten().collect())
    }

    /// The elements that a step reaches from one context node, before its predicate.
    fn axis(&self, from: Option<C::Node>, step: &Step) -> Vec<C::Node> {
        let matches = |n: &C::Node| match &step.test {
            NodeTest::AnyNode => true,
            NodeTest::Name(t) => t.matches(&self.ctx.name(*n)),
        };
        match (from, step.axis) {
            (None, Axis::Child) => self.ctx.root().into_iter().filter(matches).collect(),
            (None, _) => Vec::new(),
            (Some(n), Axis::Child) => self.ctx.children(n).into_iter().filter(matches).collect(),
            (Some(n), Axis::SelfAxis) => Some(n).into_iter().filter(matches).collect(),
            (Some(n), Axis::Parent) => self.ctx.parent(n).into_iter().filter(matches).collect(),
        }
    }

    /// Evaluates a predicate, which DFDL requires to be a number.
    fn eval_index(&self, pred: &Expr) -> Result<Value, ExprError> {
        let v = self.single_atomic(pred)?;
        if !v.prim_type().is_numeric() {
            return Err(ExprError::runtime_sde(format!(
                "The predicate '[{pred}]' must be a number, but its value '{v}' has type {}",
                v.prim_type()
            )));
        }
        Ok(v)
    }

    /// Atomizes one item. A nilled element has no value and gives `None`.
    pub fn atomize_item(&self, item: Item<C::Node>) -> Result<Option<Value>, ExprError> {
        match item {
            Item::Atomic(v) => Ok(Some(v)),
            Item::Node(n) => {
                if self.ctx.nilled(n) == Some(true) {
                    Ok(None)
                } else {
                    self.ctx.value(n).map(Some)
                }
            }
        }
    }

    pub fn atomize(&self, items: Seq<C::Node>) -> Result<Vec<Value>, ExprError> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if let Some(v) = self.atomize_item(item)? {
                out.push(v);
            }
        }
        Ok(out)
    }

    /// Evaluates and atomizes an operand that must have at most one value.
    pub fn optional_atomic(&self, e: &Expr) -> Result<Option<Value>, ExprError> {
        let mut values = self.atomize(self.eval(e, EmptyPaths::Error)?)?;
        match values.len() {
            0 => Ok(None),
            1 => Ok(values.pop()),
            n => Err(ExprError::runtime_sde(format!("'{e}' returned {n} values where a single value is required"))),
        }
    }

    /// Evaluates and atomizes an operand that must have exactly one value.
    pub fn single_atomic(&self, e: &Expr) -> Result<Value, ExprError> {
        self.optional_atomic(e)?
            .ok_or_else(|| ExprError::dynamic(format!("'{e}' returned no value where a value is required")))
    }

    pub fn ebv_of(&self, e: &Expr) -> Result<bool, ExprError> {
        let items = self.eval(e, EmptyPaths::Error)?;
        self.ebv(&items)
    }

    /// The effective boolean value of a sequence (XPath 2.0 section 2.4.3, adapted to DFDL).
    ///
    /// An empty sequence is false. A single element is false if it is nilled; otherwise its
    /// value decides, so that `{ ../flag }` tests the value of a boolean element. A sequence
    /// of several elements is true.
    pub fn ebv(&self, items: &[Item<C::Node>]) -> Result<bool, ExprError> {
        match items {
            [] => Ok(false),
            [Item::Atomic(v)] => ebv_atomic(v),
            [Item::Node(n)] => {
                if self.ctx.nilled(*n) == Some(true) {
                    return Ok(false);
                }
                match self.ctx.value(*n) {
                    Ok(v) => Ok(ebv_atomic(&v).unwrap_or(true)),
                    // A complex element has no value, but it exists.
                    Err(e) => {
                        if self.ctx.children(*n).is_empty() {
                            Err(e)
                        } else {
                            Ok(true)
                        }
                    }
                }
            }
            [Item::Node(_), ..] => Ok(true),
            _ => Err(ExprError::dynamic(format!(
                "The effective boolean value of a sequence of {} values is not defined",
                items.len()
            ))),
        }
    }

    pub fn length_units(&self, units: &str, func: &str) -> Result<LengthUnits, ExprError> {
        LengthUnits::parse(units).ok_or_else(|| {
            ExprError::runtime_sde(format!(
                "The length units of {func} must be 'bytes', 'characters' or 'bits', but are '{units}'"
            ))
        })
    }

    pub fn element_name(&self, n: C::Node) -> QName {
        self.ctx.name(n)
    }

    pub fn element_type(&self, n: C::Node) -> Option<PrimType> {
        self.ctx.prim_type(n)
    }
}

/// The 0-based position that a numeric predicate selects among `len` items.
fn position(index: &Value, len: usize) -> Option<usize> {
    let i = index.as_bigint()?.to_usize()?;
    (1..=len).contains(&i).then(|| i - 1)
}

pub(crate) fn ebv_atomic(v: &Value) -> Result<bool, ExprError> {
    match v {
        Value::Boolean(b) => Ok(*b),
        Value::String(s) | Value::AnyUri(s) => Ok(!s.is_empty()),
        Value::Integer(i) => Ok(!i.is_zero()),
        Value::Decimal(d) => Ok(!d.is_zero()),
        Value::Float(f) => Ok(*f != 0.0 && !f.is_nan()),
        Value::Double(d) => Ok(*d != 0.0 && !d.is_nan()),
        other => Err(ExprError::dynamic(format!(
            "The effective boolean value of '{other}' of type {} is not defined",
            other.prim_type()
        ))),
    }
}

/// Evaluates an expression to exactly one atomic value.
pub fn evaluate<C: Context>(e: &Expr, ctx: &C) -> Result<Value, ExprError> {
    let ev = Evaluator { ctx };
    let mut items = ev.eval(e, EmptyPaths::Error)?;
    match items.len() {
        0 => Err(ExprError::dynamic(format!("The expression '{e}' returned no value"))),
        1 => match items.pop().expect("one item") {
            Item::Atomic(v) => Ok(v),
            Item::Node(n) => {
                if ctx.nilled(n) == Some(true) {
                    Err(ExprError::dynamic(format!(
                        "The expression '{e}' selects the nilled element '{}', which has no value",
                        ctx.name(n)
                    )))
                } else {
                    ctx.value(n)
                }
            }
        },
        n => Err(ExprError::runtime_sde(format!(
            "The expression '{e}' returned {n} items, but a DFDL expression must return a single value"
        ))),
    }
}

/// Evaluates an expression and takes the effective boolean value of the result.
pub fn evaluate_bool<C: Context>(e: &Expr, ctx: &C) -> Result<bool, ExprError> {
    let ev = Evaluator { ctx };
    let items = ev.eval(e, EmptyPaths::Error)?;
    ev.ebv(&items)
}

/// The result of evaluating a constant expression, or `None` if the expression is not
/// constant.
pub fn constant_result(e: &Expr) -> Option<Result<Value, ExprError>> {
    e.is_constant().then(|| evaluate(e, &NoInfoset))
}

pub fn constant_value(e: &Expr) -> Option<Value> {
    constant_result(e)?.ok()
}

/// A context without an infoset or variables, used to fold constant expressions.
struct NoInfoset;

impl Context for NoInfoset {
    type Node = ();

    fn current(&self) -> Option<()> {
        None
    }
    fn root(&self) -> Option<()> {
        None
    }
    fn parent(&self, _: ()) -> Option<()> {
        None
    }
    fn children(&self, _: ()) -> Vec<()> {
        Vec::new()
    }
    fn name(&self, _: ()) -> QName {
        QName::default()
    }
    fn value(&self, _: ()) -> Result<Value, ExprError> {
        Err(ExprError::dynamic("There is no infoset"))
    }
    fn nilled(&self, _: ()) -> Option<bool> {
        None
    }
    fn variable(&self, name: &QName) -> Result<Value, ExprError> {
        Err(ExprError::dynamic(format!("The variable {name} is not available in a constant expression")))
    }
    fn occurs_index(&self) -> Result<u64, ExprError> {
        Err(ExprError::dynamic("There is no infoset"))
    }
    fn value_length(&self, _: (), _: LengthUnits) -> Result<u64, ExprError> {
        Err(ExprError::dynamic("There is no infoset"))
    }
    fn content_length(&self, _: (), _: LengthUnits) -> Result<u64, ExprError> {
        Err(ExprError::dynamic("There is no infoset"))
    }
    fn check_constraints(&self, _: ()) -> Result<bool, ExprError> {
        Err(ExprError::dynamic("There is no infoset"))
    }
}
