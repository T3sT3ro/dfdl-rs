//! `IPv4Checksum`: computes the checksum of an IPv4 header.

use crate::text;
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};

/// The checksum of an IPv4 header (RFC 791): its 20 bytes as 16-bit words, without the
/// checksum field. Parsing sets the variable `IPv4Checksum` to it, and unparsing also writes
/// it into the checksum field.
///
/// Daffodil does not have this layer itself. Schemas bring it as a plugin, in their own
/// namespace.
pub struct Ipv4Checksum {
    pub namespace: &'static str,
}

const LEN: usize = 20;
/// The index of the checksum field in bytes.
const CHECKSUM: usize = 10;

impl Ipv4Checksum {
    /// The layer of the schema for Ethernet, IP and TCP packets, which the schema for PCAP
    /// files uses too: <https://github.com/DFDLSchemas/ethernetIP>.
    pub const ETHERNET_IP: Ipv4Checksum =
        Ipv4Checksum { namespace: "urn:owlcyberdefense.com:schema:dfdl:IPv4Checksum:ipv4cs" };

    fn checksum(header: &[u8]) -> u16 {
        let mut sum: u32 = header
            .chunks(2)
            .enumerate()
            .filter(|(i, _)| i * 2 != CHECKSUM)
            .map(|(_, w)| u32::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)])))
            .sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }
}

impl Layer for Ipv4Checksum {
    fn name(&self) -> QName {
        QName::new(self.namespace, "IPv4Checksum")
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &[("IPv4Checksum", PrimType::UnsignedShort)]
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let header = data.get(..LEN).ok_or_else(|| text::not_enough(LEN, data.len()))?;
        Ok(Decoded { data: header.to_vec(), consumed: LEN, results: vec![Value::int(Self::checksum(header))] })
    }

    fn encode(&self, _: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        if data.len() > LEN {
            return Err(LayerError::Processing(format!("Written data amount exceeded fixed layer length of {LEN}.")));
        }
        if data.len() < LEN {
            let m = format!("The IPv4 header has {} bytes, but it must have {LEN}", data.len());
            return Err(LayerError::Processing(m));
        }
        let mut header = data.to_vec();
        let sum = Self::checksum(&header);
        header[CHECKSUM..CHECKSUM + 2].copy_from_slice(&sum.to_be_bytes());
        Ok(Encoded { data: header, results: vec![Value::int(sum)] })
    }
}
