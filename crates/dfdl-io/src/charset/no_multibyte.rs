//! Replaces `multibyte.rs` if the feature "multibyte" is off: there are no such encodings.

use super::Decoded;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultiByte {}

impl MultiByte {
    pub(super) fn by_name(_: &str) -> Option<MultiByte> {
        None
    }

    pub(super) fn by_ccsid(_: u32) -> Option<MultiByte> {
        None
    }

    pub fn name(self) -> &'static str {
        match self {}
    }

    pub(super) fn decode(self, _: impl Fn(u64) -> Option<u32>, _: u32) -> Decoded {
        match self {}
    }

    pub(super) fn encode(self, _: char) -> Option<Vec<u8>> {
        match self {}
    }
}
