//! dfdlx:parseUnparsePolicy, a Daffodil extension: a schema can be compiled for parsing,
//! unparsing or both. The policy of the root decides, and every element that has the
//! property must agree with it.

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::Diagnostic;
use dfdl_core::props::ParseUnparsePolicy;
use dfdl_ir::ElementId;

/// An element with dfdlx:parseUnparsePolicy.
pub struct PolicyUse {
    pub element: ElementId,
    pub policy: ParseUnparsePolicy,
    /// An error at the element, without its message.
    at: Diagnostic,
}

/// Records the dfdlx:parseUnparsePolicy of the element `id`, if it has one.
pub fn record(l: &mut Lowerer, ps: &PropSet, id: ElementId) -> Result<(), Diagnostic> {
    let Some(v) = ps.get("dfdlx:parseUnparsePolicy") else { return Ok(()) };
    let policy = ParseUnparsePolicy::parse(&v.value).ok_or_else(|| {
        ps.sde(format!(
            "dfdlx:parseUnparsePolicy '{}' is not one of 'both', 'parseOnly' or 'unparseOnly'",
            v.value.trim()
        ))
    })?;
    l.policies.push(PolicyUse { element: id, policy, at: ps.sde("") });
    Ok(())
}

/// The policy of the schema with root `root`. An element that has a policy must support
/// everything that the root supports.
pub fn check(l: &Lowerer, root: ElementId) -> Result<ParseUnparsePolicy, Diagnostic> {
    use ParseUnparsePolicy::*;
    let of_root = l.policies.iter().find(|p| p.element == root).map_or(Both, |p| p.policy);
    for p in &l.policies {
        let ok = match of_root {
            Both => p.policy == Both,
            ParseOnly => p.policy != UnparseOnly,
            UnparseOnly => p.policy != ParseOnly,
        };
        if !ok {
            return Err(Diagnostic {
                message: format!(
                    "The element has dfdlx:parseUnparsePolicy '{}', which is not compatible with \
                     dfdlx:parseUnparsePolicy '{of_root}' of the root element",
                    p.policy
                ),
                ..p.at.clone()
            });
        }
    }
    Ok(of_root)
}
