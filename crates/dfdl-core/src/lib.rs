//! The domain core of dfdl-rs.
//!
//! This crate holds the types that every other crate shares, and it has no I/O:
//!
//! * [`value`]: typed logical values ([`Value`]) and the XSD types ([`PrimType`]).
//! * [`qname`]: expanded names and namespace scopes.
//! * [`diag`]: diagnostics, classified as in DFDL spec section 3.2.
//! * [`props`]: enumerations of DFDL representation properties.
//! * [`rules`]: checks and behaviors that users can configure, and their profiles.
//! * [`xml`]: a minimal XML element tree, the format-neutral input of the schema compiler.
//! * [`infoset`]: the DFDL information set (spec section 4).
//! * [`ports`]: traits that adapters implement (schema resolution, infoset output, layers, functions, blobs).

pub mod diag;
pub mod infoset;
pub mod ports;
pub mod props;
pub mod qname;
pub mod rules;
pub mod value;
pub mod xml;

pub use diag::{DiagKind, Diagnostic, Diagnostics, SchemaLoc};
pub use qname::{NamespaceScope, QName};
pub use rules::{Behavior, Check, Profile, Rules};
pub use value::{Calendar, PrimType, Value};

pub use bigdecimal;
pub use num_bigint;
