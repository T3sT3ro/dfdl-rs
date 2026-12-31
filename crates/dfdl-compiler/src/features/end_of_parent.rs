//! The restrictions on dfdl:lengthKind 'endOfParent' (spec 12.3.6).
//!
//! The parent is the component whose end the element extends to: the closest element around
//! it, or a choice with dfdl:choiceLengthKind 'explicit'.

use dfdl_core::props::{LengthUnits, Representation, SeparatorPosition, SequenceKind};
use dfdl_core::{Check, Diagnostic, PrimType};
use dfdl_ir::{Content, Element, Length, Prop, Schema, SimpleType, Term, TermCommon};

/// What is around a term.
#[derive(Clone)]
struct Context {
    /// The effective length units of the parent. `None` if the parent is an element whose
    /// length does not say where it ends (dfdl:lengthKind 'implicit' or 'delimited').
    units: Option<LengthUnits>,
    /// Why a component in this place cannot extend to the end of the parent.
    obstacle: Option<String>,
}

pub fn check(schema: &Schema, warnings: &mut Vec<Diagnostic>) -> Result<(), Diagnostic> {
    let mut c = Checker { schema, warnings };
    for root in &schema.roots {
        c.element(schema.element(*root), &Context { units: Some(LengthUnits::Characters), obstacle: None })?;
    }
    Ok(())
}

struct Checker<'a> {
    schema: &'a Schema,
    warnings: &'a mut Vec<Diagnostic>,
}

impl Checker<'_> {
    fn element(&mut self, e: &Element, around: &Context) -> Result<(), Diagnostic> {
        if e.input_value_calc.is_some() {
            return Ok(());
        }
        let to_end = matches!(e.length, Length::EndOfParent);
        if to_end {
            self.check_element(e, around)?;
        }
        let Content::Complex(content) = &e.content else { return Ok(()) };
        let units = match &e.length {
            Length::Explicit { units, .. } | Length::Prefixed { units, .. } => Some(*units),
            Length::Pattern { .. } => Some(LengthUnits::Characters),
            Length::EndOfParent => around.units,
            _ => None,
        };
        self.term(content, &Context { units, obstacle: None })
    }

    fn term(&mut self, t: &Term, around: &Context) -> Result<(), Diagnostic> {
        match t {
            Term::Element(id) => self.element(self.schema.element(*id), around),
            Term::Sequence(s) => {
                let own = if s.kind != SequenceKind::Ordered {
                    Some("the sequence is unordered".to_string())
                } else if s.floating {
                    Some("the sequence has floating elements".to_string())
                } else if s.separator.as_ref().is_some_and(|p| p.position == SeparatorPosition::Postfix) {
                    Some("the sequence has a postfix separator".to_string())
                } else {
                    end_of_group(&s.common)
                };
                for (i, c) in s.children.iter().enumerate() {
                    let next = s.children[i + 1..].iter().find_map(|t| self.represented(t));
                    let next = next.map(|n| format!("it is followed by the {n}"));
                    let obstacle = next.or_else(|| own.clone()).or_else(|| around.obstacle.clone());
                    self.term(c, &Context { units: around.units, obstacle })?;
                }
                Ok(())
            }
            Term::Choice(c) => {
                let inner = match &c.length {
                    Some((_, units)) => Context { units: Some(*units), obstacle: None },
                    None => Context {
                        units: around.units,
                        obstacle: end_of_group(&c.common).or_else(|| around.obstacle.clone()),
                    },
                };
                c.branches.iter().try_for_each(|b| self.term(b, &inner))
            }
        }
    }

    /// The description of a term, if it is a group or an element with a representation.
    fn represented(&self, t: &Term) -> Option<String> {
        let common = match t {
            Term::Element(id) => {
                let e = self.schema.element(*id);
                if e.input_value_calc.is_some() {
                    return None;
                }
                &e.common
            }
            Term::Sequence(s) => &s.common,
            Term::Choice(c) => &c.common,
        };
        Some(common.description.clone())
    }

    fn check_element(&mut self, e: &Element, around: &Context) -> Result<(), Diagnostic> {
        let sde = |m: String| {
            Diagnostic::sde(format!("dfdl:lengthKind 'endOfParent' is not allowed on this element, because {m}"))
                .with_component(e.common.description.clone())
                .with_loc(Some(e.common.loc.clone()))
        };
        if e.occurs.max != Some(1) {
            return Err(sde("it can occur more than once".into()));
        }
        if e.common.markup.terminator.is_some() {
            return Err(sde("it has a terminator".into()));
        }
        if e.common.trailing_skip_bits > 0 {
            return Err(sde("its dfdl:trailingSkip is not 0".into()));
        }
        if let Some(m) = &around.obstacle {
            return Err(sde(m.clone()));
        }
        if let Some(s) = e.simple()
            && !can_extend(s)
        {
            return Err(sde(format!(
                "a binary xs:{} can only have it if it is a packed decimal number or calendar",
                s.prim.xsd_name()
            )));
        }
        // The spec does not allow the following cases, but there is only one way to read them:
        // the element extends to the end of the data that is available to its parent.
        let problem = match (&around.units, e.simple()) {
            (None, _) => Some("the length of its parent is not known: it has lengthKind 'implicit' or 'delimited'"),
            (Some(units), Some(s))
                if *units != LengthUnits::Characters && s.representation == Representation::Text && !one_byte(e) =>
            {
                Some("its encoding is not a single-byte encoding, and the length of its parent is not in characters")
            }
            _ => None,
        };
        match problem {
            Some(m) => self.schema.rules.report(Check::EndOfParent, sde(m.into()), self.warnings),
            None => Ok(()),
        }
    }
}

/// Why nothing in a group can extend beyond its end.
fn end_of_group(c: &TermCommon) -> Option<String> {
    if c.markup.terminator.is_some() {
        Some(format!("the {} around it has a terminator", kind(c)))
    } else if c.trailing_skip_bits > 0 {
        Some(format!("the dfdl:trailingSkip of the {} around it is not 0", kind(c)))
    } else {
        None
    }
}

fn kind(c: &TermCommon) -> &str {
    c.description.split(' ').next().unwrap_or_default()
}

/// True for the simple types and representations that can have any length: text, xs:hexBinary
/// and packed decimals.
fn can_extend(s: &SimpleType) -> bool {
    s.representation == Representation::Text
        || matches!(s.prim, PrimType::String | PrimType::HexBinary)
        || s.is_packed()
}

fn one_byte(e: &Element) -> bool {
    match &e.common.encoding {
        Some(Prop::Const(c)) => c.fixed_width() == Some(8),
        _ => true,
    }
}
