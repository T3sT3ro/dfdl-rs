use crate::*;
use dfdl_core::Value;
use dfdl_core::ports::{Layer, LayerError};

fn s(v: &str) -> Value {
    Value::String(v.into())
}

fn round_trip(layer: &dyn Layer, params: &[Value], data: &[u8]) -> Vec<u8> {
    let encoded = layer.encode(params, data).unwrap().data;
    let decoded = layer.decode(params, &encoded).unwrap();
    assert_eq!(decoded.data, data);
    assert_eq!(decoded.consumed, encoded.len());
    encoded
}

#[test]
fn byte_swap() {
    let d = ByteSwap::FOUR.decode(&[s("no")], b"abcdefg").unwrap();
    assert_eq!(d.data, b"dcbagfe");
    let e = ByteSwap::TWO.decode(&[s("yes")], b"abc").unwrap_err();
    assert_eq!(e, LayerError::Processing("Data length is not a multiple of 2".into()));
}

#[test]
fn base64_mime() {
    let data: Vec<u8> = (0..=255).collect();
    let encoded = round_trip(&Base64Mime, &[], &data);
    let lines: Vec<&[u8]> = encoded.split(|b| *b == b'\n').collect();
    assert!(lines[..lines.len() - 1].iter().all(|l| l.len() == 77 && l.ends_with(b"\r")));
    assert_eq!(Base64Mime.decode(&[], b"aGk=\r\nignored").unwrap().data, b"hi");
}

#[test]
fn gzip() {
    let data = b"some text, some text, some text".repeat(10);
    let mut encoded = round_trip(&Gzip, &[Value::int(9)], &data);
    // Data after the gzip member is not part of the layer.
    encoded.extend_from_slice(b"after");
    let d = Gzip.decode(&[], &encoded).unwrap();
    assert_eq!((d.data, d.consumed), (data, encoded.len() - 5));
    assert!(matches!(Gzip.encode(&[Value::int(10)], b"").unwrap_err(), LayerError::Schema(_)));
}

#[test]
fn line_folding() {
    let line = "word ".repeat(20);
    let imf = LineFolded::IMF.encode(&[], line.as_bytes()).unwrap().data;
    assert!(imf.windows(3).any(|w| w == b"\r\n "), "{}", String::from_utf8_lossy(&imf));
    assert_eq!(LineFolded::IMF.decode(&[], &imf).unwrap().data, line.as_bytes());
    let long = "x".repeat(100);
    let ical = LineFolded::ICALENDAR.encode(&[], long.as_bytes()).unwrap().data;
    assert_eq!(&ical[75..78], b"\r\n ");
    assert_eq!(LineFolded::ICALENDAR.decode(&[], &ical).unwrap().data, long.as_bytes());
}

#[test]
fn boundary_mark() {
    let params = [s("--END--"), s("iso-8859-1")];
    let d = BoundaryMark.decode(&params, b"data--END--after").unwrap();
    assert_eq!((d.data.as_slice(), d.consumed), (&b"data"[..], 11));
    assert_eq!(BoundaryMark.encode(&params, b"data").unwrap().data, b"data--END--");
}

#[test]
fn fixed_length() {
    let d = FixedLength.decode(&[Value::int(3)], b"abcdef").unwrap();
    assert_eq!((d.data.as_slice(), d.consumed), (&b"abc"[..], 3));
    assert!(FixedLength.decode(&[Value::int(3)], b"ab").is_err());
    assert!(FixedLength.encode(&[Value::int(3)], b"abcd").is_err());
}

#[test]
fn schemas_define_the_layer_namespaces() {
    // The schemas that bring a layer as a plugin define its namespace themselves.
    for name in layers().names().filter(|n| n.ns.starts_with("urn:org.apache.daffodil.")) {
        assert!(SCHEMAS.iter().any(|(_, text)| text.contains(&format!("targetNamespace=\"{}\"", name.ns))), "{name}");
    }
}

#[test]
fn ipv4_checksum() {
    // A UDP packet from 192.168.0.1 to 192.168.0.199.
    let header: Vec<u8> =
        vec![0x45, 0, 0, 0x73, 0, 0, 0x40, 0, 0x40, 0x11, 0xb8, 0x61, 0xc0, 0xa8, 0, 1, 0xc0, 0xa8, 0, 0xc7];
    let layer = Ipv4Checksum::ETHERNET_IP;
    let mut unset = header.clone();
    unset[10..12].fill(0);
    assert_eq!(layer.decode(&[], &unset).unwrap().results, [Value::int(0xb861)]);
    assert_eq!(layer.encode(&[], &unset).unwrap().data, header);
    assert!(layer.decode(&[], &header[..19]).is_err());
}
