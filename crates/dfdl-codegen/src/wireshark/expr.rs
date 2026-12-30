//! Translation of DFDL expressions to Lua.
//!
//! The Lua code of an expression uses `n`, the current node. It gives nil, a value or a list of
//! nodes, like the evaluator in `dfdl-expr`; the functions in `parser.lua` do the rest.

use super::{Generator, lua};
use dfdl_core::props::LengthUnits;
use dfdl_core::{PrimType, QName, Value};
use dfdl_expr::ast::{Axis, BinaryOp, FunctionCall, NameTest, NodeTest, Path, UnaryOp};
use dfdl_expr::{Expr, Func, constant_value};

type Result<T> = std::result::Result<T, String>;

impl Generator<'_> {
    /// A Lua function for an expression whose current element is its argument.
    pub fn function(&self, e: &Expr) -> Result<String> {
        Ok(format!("function(n) return {} end", self.expr(e, false)?))
    }

    /// Translates an expression. If `optional` is true, a path that matches no element is not
    /// an error.
    fn expr(&self, e: &Expr, optional: bool) -> Result<String> {
        if let Some(v) = constant_value(e) {
            return lua::value(&v).ok_or_else(|| format!("the calendar value '{v}'"));
        }
        Ok(match e {
            Expr::Literal(v) => return Err(format!("the literal '{v}'")),
            Expr::Variable(v) => format!("var({})", self.variable(&v.name)?),
            Expr::Path(p) => self.path(p, optional)?,
            Expr::Filter { base, predicate } => {
                format!("item({}, {}, {optional})", self.expr(base, optional)?, self.expr(predicate, false)?)
            }
            Expr::Unary { op: UnaryOp::Plus, operand } => format!("one({})", self.expr(operand, false)?),
            Expr::Unary { op: UnaryOp::Minus, operand } => format!("neg({})", self.expr(operand, false)?),
            Expr::Binary { op, left, right } => {
                let (a, b) = (self.expr(left, false)?, self.expr(right, false)?);
                match op {
                    BinaryOp::Or => format!("bool(test({a}) or test({b}))"),
                    BinaryOp::And => format!("bool(test({a}) and test({b}))"),
                    BinaryOp::Value(c) => format!("cmp(\"{}\", {a}, {b})", c.value_keyword()),
                    BinaryOp::Add => format!("calc(\"add\", {a}, {b})"),
                    BinaryOp::Sub => format!("calc(\"sub\", {a}, {b})"),
                    BinaryOp::Mul => format!("calc(\"mul\", {a}, {b})"),
                    BinaryOp::Div | BinaryOp::IDiv | BinaryOp::Mod => format!("calc(\"{}\", {a}, {b})", op.symbol()),
                }
            }
            Expr::If { condition, then_branch, else_branch } => format!(
                "cond({}, function() return {} end, function() return {} end)",
                self.expr(condition, false)?,
                self.expr(then_branch, optional)?,
                self.expr(else_branch, optional)?
            ),
            Expr::FunctionCall(c) => self.call(c, optional)?,
        })
    }

    /// The index of a variable. A prefix can be bound to another namespace than the one of the
    /// schema that defines the variable, so a unique local name is enough.
    fn variable(&self, name: &QName) -> Result<usize> {
        let variables = &self.schema.variables;
        let index = variables.iter().position(|v| v.name == *name).or_else(|| {
            let mut same = variables.iter().enumerate().filter(|(_, v)| v.name.local == name.local);
            same.next().filter(|_| same.next().is_none()).map(|(i, _)| i)
        });
        match index {
            Some(i) if variables[i].direction.applies(false) => Ok(i + 1),
            Some(_) => Err(format!("the variable {name}, which has a value only for unparsing,")),
            None => Err(format!("the unknown variable {name}")),
        }
    }

    fn path(&self, p: &Path, optional: bool) -> Result<String> {
        let mut out = if p.absolute { String::new() } else { "{ n }".to_string() };
        for (i, s) in p.steps.iter().enumerate() {
            let keys = match &s.test {
                NodeTest::AnyNode => "nil".to_string(),
                NodeTest::Name(t) => self.keys(t),
            };
            let mut args = vec![out, keys];
            let function = match s.axis {
                _ if i == 0 && p.absolute => {
                    args.remove(0);
                    "root"
                }
                Axis::Child => "child",
                Axis::Parent => "up",
                Axis::SelfAxis => "here",
            };
            if let Some(index) = &s.predicate {
                args.extend([optional.to_string(), self.expr(index, false)?]);
            } else if optional {
                args.push("true".to_string());
            } else if args.last().is_some_and(|k| k == "nil") {
                args.pop();
            }
            out = format!("{function}({})", args.join(", "));
        }
        Ok(out)
    }

    /// The elements that a name test selects: a name, or a set of names.
    fn keys(&self, t: &NameTest) -> String {
        let known = self.names.get(&t.local);
        let keys: Vec<String> = known
            .into_iter()
            .flatten()
            .filter(|ns| t.namespaces.contains(ns))
            .map(|ns| lua::string(&self.key(&QName::new(ns.clone(), t.local.clone()))))
            .collect();
        match keys.as_slice() {
            // No element of the schema has this name.
            [] => lua::string(&t.qname().to_string()),
            [k] => k.clone(),
            _ => format!("{{ {} }}", keys.iter().map(|k| format!("[{k}] = true")).collect::<Vec<_>>().join(", ")),
        }
    }

    fn call(&self, c: &FunctionCall, optional: bool) -> Result<String> {
        use Func::*;
        let refuse = || Err(format!("the function {}", c.lexical));
        let arg = |i: usize| match c.args.get(i) {
            Some(a) => self.expr(a, false),
            None => Ok("{ n }".to_string()),
        };
        // The functions that test whether elements exist accept paths that match nothing.
        let tested = |i: usize| self.expr(&c.args[i], true);
        let all = || (0..c.args.len()).map(arg).collect::<Result<Vec<_>>>().map(|a| a.join(", "));
        // The units of a length must be known here.
        let units = |i: usize| match c.args.get(i).and_then(constant_value) {
            Some(Value::String(s)) if LengthUnits::parse(&s).is_some() => Ok(lua::string(&s)),
            _ => Err(format!("the units of {}, which are not a constant", c.lexical)),
        };
        let of_type = |f: &str, t: PrimType| match t {
            PrimType::Float => Err("conversions to xs:float".to_string()),
            t if t.is_calendar() => Err(format!("conversions to {t}")),
            t => Ok(format!("F.{f}({}, \"{}\")", arg(0)?, t.xsd_name())),
        };
        Ok(match c.func {
            XsConstructor(t) if c.args.len() == 1 => of_type("cast", t)?,
            DfdlConstructor(t) if t != PrimType::HexBinary => of_type("construct", t)?,
            Not => format!("F.negate({})", tested(0)?),
            Boolean => format!("F.boolean({})", tested(0)?),
            Empty => format!("F.empty({})", tested(0)?),
            Exists => format!("F.exists({})", tested(0)?),
            Count => format!("F.count({})", tested(0)?),
            ExactlyOne => format!("F.exactly_one({})", tested(0)?),
            Data => format!("F.data({})", self.expr(&c.args[0], optional)?),
            Trace => self.expr(&c.args[0], optional)?,
            Nilled => format!("F.nilled({})", arg(0)?),
            Error => {
                let args = (0..c.args.len()).map(tested).collect::<Result<Vec<_>>>()?;
                format!("F.error({})", args.join(", "))
            }
            String => format!("F.string({})", arg(0)?),
            StringLength => format!("F.string_length({})", arg(0)?),
            Concat => format!("F.concat({})", all()?),
            Substring => format!("F.substring({})", all()?),
            UpperCase => format!("F.upper_case({})", arg(0)?),
            LowerCase => format!("F.lower_case({})", arg(0)?),
            Contains => format!("F.contains({})", all()?),
            StartsWith => format!("F.starts_with({})", all()?),
            EndsWith => format!("F.ends_with({})", all()?),
            SubstringBefore => format!("F.substring_before({})", all()?),
            SubstringAfter => format!("F.substring_after({})", all()?),
            Abs => format!("F.abs({})", arg(0)?),
            Ceiling => format!("F.ceiling({})", arg(0)?),
            Floor => format!("F.floor({})", arg(0)?),
            Round => format!("F.round({})", arg(0)?),
            OccursIndex => "F.occurs_index()".to_string(),
            LookAhead => format!("F.look_ahead({})", all()?),
            CurrentPosition => match c.args.first().and_then(constant_value) {
                Some(Value::String(u)) if u == "bits" || u == "bytes" => format!("F.current_position(\"{u}\")"),
                _ => return refuse(),
            },
            ValueLength => format!("F.value_length({}, {})", arg(0)?, units(1)?),
            ContentLength => format!("F.content_length({}, {})", arg(0)?, units(1)?),
            CheckConstraints => {
                self.checks_facets.set(true);
                format!("F.check_constraints({})", tested(0)?)
            }
            CheckRangeInclusive => format!("F.check_range({}, true)", all()?),
            CheckRangeExclusive => format!("F.check_range({}, false)", all()?),
            TestBit => format!("F.test_bit({})", all()?),
            BitAnd => format!("F.bit_and({})", all()?),
            BitOr => format!("F.bit_or({})", all()?),
            BitXor => format!("F.bit_xor({})", all()?),
            _ => return refuse(),
        })
    }
}
