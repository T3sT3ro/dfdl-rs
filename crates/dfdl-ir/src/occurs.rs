//! Arrays and optional elements (spec 16).

use crate::Prop;
use dfdl_core::props::OccursCountKind;

#[derive(Clone, Debug)]
pub struct Occurs {
    pub min: u64,
    /// `None` means unbounded.
    pub max: Option<u64>,
    pub kind: OccursCountKind,
    /// dfdl:occursCount, for occursCountKind 'expression'.
    pub count: Option<Prop<u64>>,
    /// dfdl:occursStopValue, for occursCountKind 'stopValue'.
    pub stop_values: Vec<String>,
}

impl Occurs {
    pub const ONE: Occurs =
        Occurs { min: 1, max: Some(1), kind: OccursCountKind::Implicit, count: None, stop_values: Vec::new() };
}
