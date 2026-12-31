//! DFDL properties grouped by feature slice. Each module reads the properties of one
//! feature from a [`PropSet`](crate::props::PropSet) and produces its part of the IR.

pub mod appinfo;
pub mod binary;
pub mod charsets;
pub mod common;
pub mod end_of_parent;
pub mod group;
pub mod layer;
pub mod length;
pub mod nil;
pub mod occurs;
pub mod paths;
pub mod policy;
pub mod rep_type;
pub mod simple;
pub mod statements;
pub mod text;
pub mod variables;
