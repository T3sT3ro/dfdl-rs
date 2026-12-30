//! The parser state and backtracking support.

use dfdl_core::infoset::{Infoset, InfosetMark, NodeId};
use dfdl_core::{Behavior, Check, Diagnostic, Value};
use dfdl_io::{BitOrder, BitReader, BitWriter, ByteOrder, Charset};
use dfdl_ir::literals::Literal;
use dfdl_ir::{FillByte, NoFillByte, Schema};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// A failure while parsing.
#[derive(Clone, Debug)]
pub enum PErr {
    /// A processing error: the data does not match. Points of uncertainty catch it.
    Parse(Diagnostic),
    /// An error that always ends the parse: a schema definition error found at runtime, or
    /// data that exceeds a limit of the tunables.
    Sde(Diagnostic),
}

impl PErr {
    /// Adds a schema location if the diagnostic has none.
    pub fn with_loc(self, loc: &dfdl_core::SchemaLoc) -> PErr {
        match self {
            PErr::Parse(d) => PErr::Parse(d.with_loc(Some(loc.clone()))),
            PErr::Sde(d) => PErr::Sde(d.with_loc(Some(loc.clone()))),
        }
    }

    pub fn diagnostic(&self) -> &Diagnostic {
        match self {
            PErr::Parse(d) | PErr::Sde(d) => d,
        }
    }
}

pub type PResult<T> = Result<T, PErr>;

/// The state of one variable instance (spec 18.2.2).
#[derive(Clone, Debug, Default)]
pub struct VarInstance {
    pub value: Option<Value>,
    /// The value was set by dfdl:setVariable (or externally).
    pub set: bool,
    /// The value was read; it cannot be set any more.
    pub read: bool,
    /// Unparsing: the default value needs a value that only a later pass knows.
    pub unknown: bool,
}

/// Variable instances: one stack per defined variable.
#[derive(Clone, Debug, Default)]
pub struct Vars {
    pub stacks: Vec<Vec<VarInstance>>,
    /// The default values that were provided externally or calculated before processing
    /// started, by variable.
    pub defaults: Vec<Option<Value>>,
    /// Variables whose default value is being computed, to detect circular definitions.
    pub evaluating: Vec<usize>,
}

/// What kind of markup a delimiter frame holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DelimKind {
    Separator,
    Terminator,
}

/// Delimiters that are in scope while parsing the content of a term.
#[derive(Clone, Debug)]
pub struct DelimFrame {
    pub kind: DelimKind,
    pub delims: Vec<Literal>,
    pub charset: Charset,
    pub ignore_case: bool,
}

/// A point of uncertainty (spec 9.3.3).
#[derive(Clone, Copy, Debug, Default)]
pub struct Pou {
    /// A discriminator (or an initiator with initiatedContent) resolved it.
    pub resolved: bool,
    /// A group that may be empty in a sequence with separators. The parser backtracks it
    /// like a point of uncertainty, but the spec does not count it as one, so a
    /// discriminator inside it resolves an enclosing point of uncertainty.
    pub group: bool,
}

impl Pou {
    /// Resolves the last `n` points of uncertainty: the initiator of a term was found.
    pub fn initiator_found(pous: &mut [Pou], n: usize) {
        let k = pous.len().saturating_sub(n);
        for p in &mut pous[k..] {
            p.resolved = true;
        }
    }

    /// Resolves the nearest enclosing point of uncertainty that is unresolved (spec
    /// 9.3.3.1). Groups on the way are resolved too, so they are not backtracked.
    pub fn discriminate(pous: &mut [Pou]) {
        for p in pous.iter_mut().rev().filter(|p| !p.resolved) {
            p.resolved = true;
            if !p.group {
                break;
            }
        }
    }
}

/// A saved state for backtracking.
#[derive(Clone, Debug)]
pub struct Mark {
    pub pos: u64,
    bit_order: BitOrder,
    infoset: InfosetMark,
    vars: Vars,
    warnings: usize,
}

/// Holds the data that layers decode while parsing, for as long as the parse.
pub type Buffers = typed_arena::Arena<Vec<u8>>;

/// Identifies one occurrence of a choice in the augmented infoset (unparsing).
pub type ChoiceKey = (NodeId, usize, *const dfdl_ir::Choice);

pub struct PState<'a> {
    pub schema: &'a Schema,
    /// The data being parsed: the input, or the data that a layer decoded.
    pub input: BitReader<'a>,
    pub buffers: &'a Buffers,
    /// Where the data of blobs comes from when unparsing.
    pub blobs: Option<std::sync::Arc<dyn dfdl_core::ports::BlobStore>>,
    /// When unparsing, match the elements of the input by local name only.
    pub match_local_names: bool,
    /// The current position in bits.
    pub pos: u64,
    /// The end of the current enclosing length, in bits.
    pub limit: u64,
    pub infoset: Infoset,
    /// The element whose content is being parsed; new elements become its children.
    pub parent: Option<NodeId>,
    pub vars: RefCell<Vars>,
    pub delims: Vec<DelimFrame>,
    pub pous: Vec<Pou>,
    /// The number of points of uncertainty at the top of `pous` that were pushed for the
    /// term that starts next: its choice branch and its optional occurrence. With
    /// initiatedContent, only the initiator of that term resolves them (spec 14, 15).
    pub pous_for_next_term: usize,
    /// 1-based index of the current occurrence of each enclosing array.
    pub occurs_index: Vec<u64>,
    pub warnings: Vec<Diagnostic>,
    /// The last bit order used, to align when it changes (spec 11.3).
    pub bit_order: BitOrder,
    /// The number of elements parsed so far, to stop runaway parses.
    pub steps: u64,
    /// The data that unparsing writes. `pos` is its length.
    pub out: BitWriter,
    /// Unparsing: the number of times an expression needed a length or a value that is not
    /// known yet. A later pass knows it from the earlier pass.
    pub pending: Cell<u32>,
    /// Unparsing: elements whose dfdl:outputValueCalc could not be computed in this pass and
    /// hold a placeholder value.
    pub provisional: HashSet<NodeId>,
    /// Unparsing: this pass may write placeholders for values that are not known yet.
    pub placeholders: bool,
    /// Unparsing: the number of this pass, from 1.
    pub pass: usize,
    /// Unparsing: this pass used a length of the pass before that is no longer right.
    pub outdated: bool,
    /// Unparsing: the branch that the augmented infoset chose for a choice, by the choice's
    /// parent node, the index of its first child node and the choice itself.
    pub choice_branches: HashMap<ChoiceKey, usize>,
    /// The processor is unparsing, not parsing.
    pub unparsing: bool,
}

/// The most elements that one parse may create, including ones that were backtracked.
pub const MAX_STEPS: u64 = 20_000_000;

impl<'a> PState<'a> {
    pub fn new(schema: &'a Schema, input: BitReader<'a>, buffers: &'a Buffers) -> Self {
        let mut stacks = Vec::new();
        for _ in &schema.variables {
            stacks.push(vec![VarInstance::default()]);
        }
        PState {
            schema,
            input,
            buffers,
            blobs: None,
            match_local_names: false,
            pos: 0,
            limit: input.bit_len(),
            infoset: Infoset::new(),
            parent: None,
            vars: RefCell::new(Vars { stacks, ..Default::default() }),
            delims: Vec::new(),
            pous: Vec::new(),
            pous_for_next_term: 0,
            occurs_index: Vec::new(),
            warnings: Vec::new(),
            bit_order: BitOrder::MostSignificantBitFirst,
            steps: 0,
            out: BitWriter::new(),
            pending: Cell::new(0),
            provisional: HashSet::new(),
            placeholders: false,
            pass: 1,
            outdated: false,
            choice_branches: HashMap::new(),
            unparsing: false,
        }
    }

    pub fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            bit_order: self.bit_order,
            infoset: self.infoset.mark(self.parent),
            vars: self.vars.borrow().clone(),
            warnings: self.warnings.len(),
        }
    }

    pub fn reset(&mut self, m: &Mark) {
        self.pos = m.pos;
        self.bit_order = m.bit_order;
        self.infoset.reset(m.infoset);
        *self.vars.borrow_mut() = m.vars.clone();
        self.warnings.truncate(m.warnings);
    }

    /// True if the first infoset node added since `m` is nil.
    pub fn nil_since(&self, m: &Mark) -> bool {
        self.infoset.first_since(m.infoset).is_some_and(|n| self.infoset.node(n).nilled)
    }

    /// True if a simple element was added to the infoset since `m`.
    pub fn added_simple(&self, m: &Mark) -> bool {
        self.infoset.since(m.infoset).iter().any(|n| n.prim.is_some())
    }

    /// Removes the infoset nodes added since `m`, but keeps the position and variables.
    pub fn drop_nodes(&mut self, m: &Mark) {
        self.infoset.reset(m.infoset);
    }

    /// Bits left before the current limit.
    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.pos)
    }

    /// A parse error at the current position.
    pub fn pe(&self, msg: impl Into<String>) -> PErr {
        PErr::Parse(Diagnostic::parse_error(msg).at_bit(self.pos))
    }

    pub fn pe_for(&self, what: &str, msg: impl Into<String>) -> PErr {
        PErr::Parse(Diagnostic::parse_error(msg).with_component(what.to_string()).at_bit(self.pos))
    }

    /// Data that exceeds a limit of the tunables. Points of uncertainty do not catch this
    /// error.
    pub fn limit(&self, what: &str, msg: impl Into<String>) -> PErr {
        let kind = if self.unparsing { dfdl_core::DiagKind::UnparseError } else { dfdl_core::DiagKind::ParseError };
        PErr::Sde(Diagnostic::new(kind, msg).with_component(what.to_string()).at_bit(self.pos))
    }

    pub fn sde(&self, what: &str, msg: impl Into<String>) -> PErr {
        PErr::Sde(
            Diagnostic::new(dfdl_core::DiagKind::RuntimeSchemaDefinitionError, msg)
                .with_component(what.to_string())
                .at_bit(self.pos),
        )
    }

    /// Reports a problem in the schema that `check` found while processing data, with the
    /// level of the check.
    pub fn report(&mut self, check: Check, what: &str, msg: String) -> PResult<()> {
        let d = self.sde(what, msg).diagnostic().clone();
        self.schema.rules.report(check, d, &mut self.warnings).map_err(PErr::Sde)
    }

    /// Moves forward to the next multiple of `bits`. Fails if that passes the limit.
    pub fn align(&mut self, bits: u64) -> PResult<()> {
        if bits <= 1 {
            return Ok(());
        }
        let r = self.pos % bits;
        if r != 0 {
            let to = self.pos + (bits - r);
            if to > self.limit {
                return Err(self.pe(format!("Insufficient data to align to {bits} bits")));
            }
            self.pos = to;
        }
        Ok(())
    }

    pub fn skip(&mut self, bits: u64) -> PResult<()> {
        if bits > self.remaining() {
            return Err(self.pe(format!("Insufficient data to skip {bits} bits: {} bits available", self.remaining())));
        }
        self.pos += bits;
        Ok(())
    }

    /// Writes `bits` bits of the fill byte (unparsing).
    pub fn write_fill(&mut self, bits: u64, fill: FillByte, what: &str) -> PResult<()> {
        if bits == 0 {
            return Ok(());
        }
        let fill = fill.map_err(|e| {
            let m = match e {
                NoFillByte::NotDefined => "Property fillByte is not defined".to_string(),
                NoFillByte::NotOneByte(cs) => format!(
                    "Property fillByte must be a byte entity or a single-byte character in the encoding {}",
                    cs.name()
                ),
                NoFillByte::EncodingNotKnown(_) => "The encoding of the property fillByte is not known".to_string(),
            };
            self.sde(what, m)
        })?;
        // Bit K of a byte comes from bit K of the fill byte (spec 13.7.1.2). Daffodil writes the
        // low bits of the fill byte where less than a byte is filled.
        let low_bits = self.schema.rules.like_daffodil(Behavior::FillBits);
        let mut left = bits;
        while left > 0 {
            let used = self.out.bit_len() % 8;
            let n = left.min(8 - used);
            let skipped = match self.bit_order {
                _ if low_bits => 0,
                BitOrder::MostSignificantBitFirst => 8 - used - n,
                BitOrder::LeastSignificantBitFirst => used,
            };
            self.write_low_bits(fill >> skipped, n as u32);
            left -= n;
        }
        self.pos = self.out.bit_len();
        Ok(())
    }

    /// Fills text whose length is in characters of `width` bits, which is less than a byte.
    /// Each character gets the low bits of the fill byte, so that it can be decoded again
    /// (spec 12.3.7.1).
    pub fn write_fill_characters(&mut self, bits: u64, width: u32, fill: u8) {
        for _ in 0..bits / u64::from(width) {
            self.write_low_bits(fill, width);
        }
        self.pos = self.out.bit_len();
    }

    fn write_low_bits(&mut self, byte: u8, n: u32) {
        let v = u64::from(byte) & ((1u64 << n) - 1);
        self.out.write_unsigned(v, n, ByteOrder::BigEndian, self.bit_order);
    }

    /// Writes fill up to the next multiple of `bits` (unparsing).
    pub fn write_align(&mut self, bits: u64, fill: FillByte, what: &str) -> PResult<()> {
        if bits > 1 && !self.pos.is_multiple_of(bits) {
            return self.write_fill(bits - self.pos % bits, fill, what);
        }
        Ok(())
    }

    /// Evaluates with `f`, and tells whether a failure came from a value that a later
    /// unparse pass will know (unparsing).
    pub fn pending_failure<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<Result<T, PErr>> {
        let before = self.pending.get();
        match f(self) {
            Ok(v) => Ok(Ok(v)),
            Err(e) if self.placeholders && self.pending.get() > before => Ok(Err(e)),
            Err(e) => Err(e),
        }
    }

    /// Removes the output after `pos` (unparsing).
    pub fn truncate_output(&mut self, pos: u64) {
        self.out.truncate(pos, self.bit_order);
        self.pos = self.out.bit_len();
    }

    /// An unparse error at the current position.
    pub fn ue_for(&self, what: &str, msg: impl Into<String>) -> PErr {
        PErr::Parse(
            Diagnostic::new(dfdl_core::DiagKind::UnparseError, msg).with_component(what.to_string()).at_bit(self.pos),
        )
    }

    /// Runs `framing`, the leading skip and alignment of a term, and uses the bit order of
    /// the term. The bit order changes before the framing on a byte boundary, and otherwise
    /// after it, where the alignment can have reached a byte boundary.
    pub fn with_bit_order(
        &mut self,
        bo: BitOrder,
        what: &str,
        framing: impl FnOnce(&mut Self) -> PResult<()>,
    ) -> PResult<()> {
        if self.pos.is_multiple_of(8) {
            self.use_bit_order(bo, what)?;
        }
        framing(self)?;
        self.use_bit_order(bo, what)
    }

    /// Uses a bit order; a change of bit order must happen on a byte boundary.
    pub fn use_bit_order(&mut self, bo: BitOrder, what: &str) -> PResult<()> {
        if bo != self.bit_order {
            if !self.pos.is_multiple_of(8) {
                let m = format!(
                    "dfdl:bitOrder can only change on a byte boundary, but the position is bit {} of the data \
                     (counting from 1)",
                    self.pos + 1
                );
                return Err(self.sde(what, m));
            }
            self.bit_order = bo;
        }
        Ok(())
    }
}
