//! Evaluates DFDL expressions against the infoset that is being built.

use crate::state::{PErr, PResult, PState};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::LengthUnits;
use dfdl_core::{DiagKind, Diagnostic, PrimType, QName, Value};
use dfdl_expr::{CompiledExpr, Context, ExprError, ExprErrorKind};
use dfdl_io::ByteOrder;
use dfdl_ir::{ElementId, Prop};
use num_bigint::{BigInt, Sign};

/// A node handle for expressions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRef {
    Real(NodeId),
    /// An element that does not exist yet, such as the array element whose
    /// dfdl:occursCount is being evaluated. Only its parent can be reached.
    Pending {
        parent: Option<NodeId>,
        decl: ElementId,
    },
}

pub struct ExprCtx<'s, 'a> {
    pub st: &'s PState<'a>,
    pub current: Option<NodeRef>,
}

impl ExprCtx<'_, '_> {
    /// An error for a value that is not known yet. Unparsing counts these, because a later
    /// pass may know the value.
    pub fn not_yet(&self, msg: String) -> ExprError {
        self.st.pending.set(self.st.pending.get() + 1);
        ExprError::dynamic(msg)
    }

    /// Checks that the `kind` length of a node can be known. When parsing, the length of an
    /// element that is not complete depends on the expression itself, which is a deadlock and
    /// so a Schema Definition Error (spec 18.6).
    fn check_complete(&self, id: NodeId, kind: &str) -> Result<(), ExprError> {
        let mut open = self.st.parent;
        while !self.st.unparsing
            && let Some(o) = open
        {
            let node = self.st.infoset.node(o);
            if o == id {
                return Err(ExprError::always_sde(format!(
                    "{kind} length unknown: the expression is inside the element {}, whose content is not complete",
                    node.name
                )));
            }
            open = node.parent;
        }
        Ok(())
    }

    fn real(&self, n: NodeRef) -> Result<NodeId, ExprError> {
        match n {
            NodeRef::Real(id) => Ok(id),
            NodeRef::Pending { decl, .. } => {
                Err(ExprError::dynamic(format!("Element {} has no value yet", self.st.schema.element(decl).name)))
            }
        }
    }
}

impl Context for ExprCtx<'_, '_> {
    type Node = NodeRef;

    fn current(&self) -> Option<NodeRef> {
        self.current
    }

    fn root(&self) -> Option<NodeRef> {
        self.st.infoset.root().map(NodeRef::Real)
    }

    fn parent(&self, n: NodeRef) -> Option<NodeRef> {
        match n {
            NodeRef::Real(id) => self.st.infoset.node(id).parent.map(NodeRef::Real),
            NodeRef::Pending { parent, .. } => parent.map(NodeRef::Real),
        }
    }

    fn children(&self, n: NodeRef) -> Vec<NodeRef> {
        match n {
            NodeRef::Real(id) => self.st.infoset.node(id).children.iter().map(|c| NodeRef::Real(*c)).collect(),
            NodeRef::Pending { .. } => Vec::new(),
        }
    }

    fn name(&self, n: NodeRef) -> QName {
        match n {
            NodeRef::Real(id) => self.st.infoset.node(id).name.clone(),
            NodeRef::Pending { decl, .. } => self.st.schema.element(decl).name.clone(),
        }
    }

    fn value(&self, n: NodeRef) -> Result<Value, ExprError> {
        let id = self.real(n)?;
        let node = self.st.infoset.node(id);
        if node.nilled {
            return Err(ExprError::dynamic(format!("Element {} is nilled", node.name)));
        }
        if node.prim.is_none() {
            return Err(ExprError::dynamic(format!("Element {} is complex and has no value", node.name)));
        }
        if self.st.provisional.contains(&id) {
            return Err(self.not_yet(format!("Element {} does not have a value yet", node.name)));
        }
        node.value.clone().ok_or_else(|| {
            if self.current == Some(n) {
                ExprError::dynamic(format!(
                    "Element {} does not have a value yet: the expression is self-referencing, because it \
                     needs the value of its own element",
                    node.name
                ))
            } else {
                self.not_yet(format!("Element {} does not have a value yet", node.name))
            }
        })
    }

    fn nilled(&self, n: NodeRef) -> Option<bool> {
        let NodeRef::Real(id) = n else { return None };
        let node = self.st.infoset.node(id);
        let decl = self.st.schema.element(ElementId(node.decl));
        decl.nillable.then_some(node.nilled)
    }

    fn variable(&self, name: &QName) -> Result<Value, ExprError> {
        crate::features::statements::read_variable(self.st, name)
    }

    fn occurs_index(&self) -> Result<u64, ExprError> {
        self.st
            .occurs_index
            .last()
            .copied()
            .ok_or_else(|| ExprError::dynamic("dfdl:occursIndex() is only allowed inside an array"))
    }

    fn value_length(&self, n: NodeRef, units: LengthUnits) -> Result<u64, ExprError> {
        let id = self.real(n)?;
        let node = self.st.infoset.node(id);
        if node.value_range.is_none() {
            self.check_complete(id, "Value")?;
        }
        let range = node.value_range.or(node.content_range);
        let (s, e) = range.ok_or_else(|| self.not_yet("The value length is not known yet".into()))?;
        length_in(units, e - s, node.value.as_ref())
    }

    fn content_length(&self, n: NodeRef, units: LengthUnits) -> Result<u64, ExprError> {
        let id = self.real(n)?;
        let node = self.st.infoset.node(id);
        if node.content_range.is_none() {
            self.check_complete(id, "Content")?;
        }
        let (s, e) = node.content_range.ok_or_else(|| self.not_yet("The content length is not known yet".into()))?;
        length_in(units, e - s, node.value.as_ref())
    }

    fn check_constraints(&self, n: NodeRef) -> Result<bool, ExprError> {
        let id = self.real(n)?;
        let node = self.st.infoset.node(id);
        if node.prim.is_some() && !node.nilled {
            self.value(n)?;
        }
        Ok(crate::features::validation::check_node(self.st, id).is_ok())
    }

    /// Reads the bits as a big-endian number in the current bit order.
    fn current_position(&self) -> Result<u64, ExprError> {
        Ok(self.st.pos)
    }

    fn look_ahead(&self, offset: u64, bits: u64) -> Result<BigInt, ExprError> {
        let pos = self.st.pos + offset;
        let bytes = self.st.input.read_unsigned_le_bytes(pos, bits, ByteOrder::BigEndian, self.st.bit_order);
        let available = self.st.input.bit_len().saturating_sub(self.st.pos);
        bytes.map(|le| BigInt::from_bytes_le(Sign::Plus, &le)).ok_or_else(|| {
            ExprError::dynamic(format!(
                "dfdlx:lookAhead: insufficient bits available: it needs {} bit(s) after the current position, \
                 but only {available} are available",
                offset + bits
            ))
        })
    }

    fn prim_type(&self, n: NodeRef) -> Option<PrimType> {
        match n {
            NodeRef::Real(id) => {
                let node = self.st.infoset.node(id);
                self.st.schema.element(ElementId(node.decl)).simple().map(|s| s.prim)
            }
            NodeRef::Pending { decl, .. } => self.st.schema.element(decl).simple().map(|s| s.prim),
        }
    }
}

fn length_in(units: LengthUnits, bits: u64, value: Option<&Value>) -> Result<u64, ExprError> {
    Ok(match units {
        LengthUnits::Bits => bits,
        LengthUnits::Bytes => bits.div_ceil(8),
        LengthUnits::Characters => match value {
            Some(Value::String(s)) => s.chars().count() as u64,
            _ => return Err(ExprError::dynamic("Length in characters is only known for strings")),
        },
    })
}

/// Maps an expression failure to a parse failure.
pub fn expr_err(e: ExprError, what: &str, pos: u64) -> PErr {
    let d = |k| Diagnostic::new(k, e.message.clone()).with_component(what.to_string()).at_bit(pos);
    match e.kind {
        ExprErrorKind::Dynamic => PErr::Parse(d(DiagKind::ParseError)),
        ExprErrorKind::Static | ExprErrorKind::RuntimeSde | ExprErrorKind::AlwaysSde => {
            PErr::Sde(d(DiagKind::RuntimeSchemaDefinitionError))
        }
    }
}

/// Evaluates an expression with `current` as the context element.
pub fn eval(st: &PState<'_>, e: &CompiledExpr, current: Option<NodeRef>, what: &str) -> PResult<Value> {
    let ctx = ExprCtx { st, current };
    e.evaluate(&ctx).map_err(|err| expr_err(err, what, st.pos))
}

pub fn eval_bool(st: &PState<'_>, e: &CompiledExpr, current: Option<NodeRef>, what: &str) -> PResult<bool> {
    let ctx = ExprCtx { st, current };
    e.evaluate_bool(&ctx).map_err(|err| expr_err(err, what, st.pos))
}

/// Evaluates the test of a discriminator. A test that cannot be evaluated, for example
/// because a path names an element that was not parsed, says that the branch is wrong, so it
/// is a parse error. Some errors stay Schema Definition Errors; see [`ExprErrorKind::AlwaysSde`].
pub fn eval_discriminator(st: &PState<'_>, e: &CompiledExpr, current: Option<NodeRef>, what: &str) -> PResult<bool> {
    let ctx = ExprCtx { st, current };
    e.evaluate_bool(&ctx).map_err(|mut err| {
        if err.kind != ExprErrorKind::AlwaysSde {
            err.kind = ExprErrorKind::Dynamic;
        }
        expr_err(err, what, st.pos)
    })
}

/// Evaluates a property: a constant, or an expression whose value is converted.
pub fn prop<T: Clone>(
    st: &PState<'_>,
    p: &Prop<T>,
    current: Option<NodeRef>,
    what: &str,
    conv: impl Fn(&Value) -> Result<T, String>,
) -> PResult<T> {
    match p {
        Prop::Const(t) => Ok(t.clone()),
        Prop::Expr(e) => {
            let v = eval(st, e, current, what)?;
            conv(&v).map_err(|m| st.sde(what, m))
        }
    }
}

/// Converts an expression value to a length or count.
pub fn to_u64(v: &Value) -> Result<u64, String> {
    v.cast_to(PrimType::UnsignedLong)
        .ok()
        .and_then(|x| x.as_u64())
        .ok_or_else(|| format!("Expected a non-negative integer, got '{v}'"))
}

/// Converts the value of the property `name` to a length or count.
pub fn non_negative(name: &'static str) -> impl Fn(&Value) -> Result<u64, String> {
    move |v| to_u64(v).map_err(|_| format!("{name} must be a non-negative integer, not '{v}'"))
}

pub fn to_string(v: &Value) -> Result<String, String> {
    Ok(v.to_canonical_string())
}
