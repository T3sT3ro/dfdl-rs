//! Daffodil extensions for dfdl-rs.
//!
//! Apache Daffodil extends DFDL with layers (`dfdlx:layer`): transforms of the data of a
//! sequence, such as compression or checksums. This crate implements the layers that
//! Daffodil provides, as adapters of the [`Layer`] port:
//!
//! * `twobyteswap` and `fourbyteswap` reverse the bytes of each word.
//! * `base64_MIME` decodes and encodes base64 with MIME line breaks.
//! * `gzip` decompresses and compresses gzip data.
//! * `lineFolded_IMF` and `lineFolded_iCalendar` unfold and fold long lines.
//! * `boundaryMark` ends the data at a boundary mark.
//! * `fixedLength` gives the data a fixed length.
//!
//! A layer reads and sets variables in its namespace. A schema that uses a layer imports the
//! schema that defines these variables. [`SCHEMAS`] holds these schemas and the
//! `DFDLGeneralFormat` schemas that many DFDL schemas include, at the locations where
//! Daffodil has them.

mod layers;
#[cfg(test)]
mod tests;
mod text;

use dfdl_core::ports::{Layer, Layers};
use std::sync::Arc;

pub use layers::{Base64Mime, BoundaryMark, ByteSwap, FixedLength, Gzip, Ipv4Checksum, LineFolded};

/// The layers of Daffodil, and layers that public schemas bring as plugins for Daffodil.
pub fn layers() -> Layers {
    let all: [Arc<dyn Layer>; 9] = [
        Arc::new(ByteSwap::TWO),
        Arc::new(ByteSwap::FOUR),
        Arc::new(Base64Mime),
        Arc::new(Gzip),
        Arc::new(LineFolded::IMF),
        Arc::new(LineFolded::ICALENDAR),
        Arc::new(BoundaryMark),
        Arc::new(FixedLength),
        Arc::new(Ipv4Checksum::ETHERNET_IP),
    ];
    let mut l = Layers::new();
    for layer in all {
        l.add(layer);
    }
    l
}

macro_rules! schema {
    ($path:literal) => {
        (concat!("/", $path), include_str!(concat!("../schemas/", $path)))
    };
}

/// The schemas of Daffodil by absolute schema location: the `DFDLGeneralFormat` schemas and
/// the schemas that define the variables of the layers.
pub const SCHEMAS: &[(&str, &str)] = &[
    schema!("org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"),
    schema!("org/apache/daffodil/xsd/DFDLGeneralFormatBase.dfdl.xsd"),
    schema!("org/apache/daffodil/xsd/DFDLGeneralFormatPortable.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/base64_MIMELayer.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/boundaryMarkLayer.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/byteSwapLayer.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/fixedLengthLayer.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/gzipLayer.dfdl.xsd"),
    schema!("org/apache/daffodil/layers/xsd/lineFoldedLayer.dfdl.xsd"),
];
