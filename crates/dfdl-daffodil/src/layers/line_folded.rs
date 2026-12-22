//! `lineFolded_IMF` and `lineFolded_iCalendar`: line folding of Internet Message Format (RFC
//! 2822) and of iCalendar (RFC 5545).

use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{QName, Value};

const NS: &str = "urn:org.apache.daffodil.layers.lineFolded";

/// Unfolds lines when parsing, and folds lines that are too long when unparsing.
///
/// IMF unfolds by removing each CRLF that a space or tab follows, and folds a long line
/// before its last space or tab: a line without spaces or tabs stays long. iCalendar removes
/// the space or tab too, and folds after 75 bytes with CRLF and a space. The layer works on
/// bytes, so a fold can split a character of a multibyte encoding, as some writers do.
/// Unparsing writes each line ending as CRLF.
pub struct LineFolded {
    name: &'static str,
    icalendar: bool,
}

impl LineFolded {
    pub const IMF: LineFolded = LineFolded { name: "lineFolded_IMF", icalendar: false };
    pub const ICALENDAR: LineFolded = LineFolded { name: "lineFolded_iCalendar", icalendar: true };

    /// The longest line, without its line ending.
    fn line_length(&self) -> usize {
        if self.icalendar { 75 } else { 78 }
    }
}

impl Layer for LineFolded {
    fn name(&self) -> QName {
        QName::new(NS, self.name)
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let mut out = Vec::with_capacity(data.len());
        let mut i = 0;
        while i < data.len() {
            if data[i..].starts_with(b"\r\n") && matches!(data.get(i + 2), Some(b' ' | b'\t')) {
                i += if self.icalendar { 3 } else { 2 };
                continue;
            }
            out.push(data[i]);
            i += 1;
        }
        Ok(Decoded { data: out, consumed: data.len(), results: vec![] })
    }

    fn encode(&self, _: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let mut f = Folder { out: Vec::with_capacity(data.len()), line: Vec::new(), max: self.line_length() };
        for &b in data {
            f.write(b, self.icalendar);
        }
        f.out.append(&mut f.line);
        Ok(Encoded { data: f.out, results: vec![] })
    }
}

/// Folds lines as the line folding stream of Daffodil does.
struct Folder {
    out: Vec<u8>,
    line: Vec<u8>,
    max: usize,
}

impl Folder {
    fn flush(&mut self) {
        self.out.append(&mut self.line);
    }

    fn write(&mut self, b: u8, icalendar: bool) {
        let after_cr = self.line.last() == Some(&b'\r');
        if self.line.len() < self.max {
            match b {
                b'\r' => self.line.push(b),
                b'\n' => {
                    if !after_cr {
                        self.line.push(b'\r');
                    }
                    self.line.push(b'\n');
                    self.flush();
                }
                _ if after_cr => {
                    // A CR alone becomes CRLF.
                    self.line.push(b'\n');
                    self.flush();
                    self.line.push(b);
                }
                _ => self.line.push(b),
            }
        } else if icalendar {
            self.line.extend_from_slice(b"\r\n ");
            self.flush();
            self.line.push(b);
        } else {
            // Folds before the last space or tab, which starts the next line.
            match (1..self.line.len()).rev().find(|i| matches!(self.line[*i], b' ' | b'\t')) {
                Some(i) => {
                    self.out.extend_from_slice(&self.line[..i]);
                    self.out.extend_from_slice(b"\r\n");
                    self.line.drain(..i);
                }
                None => self.flush(),
            }
            self.line.push(b);
        }
    }
}
