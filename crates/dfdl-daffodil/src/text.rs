//! Parameter values and encodings for layers.

use dfdl_core::Value;
use dfdl_core::ports::LayerError;
use dfdl_io::Charset;

/// A parameter as a string.
pub fn string(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_canonical_string())
}

/// A parameter as an integer.
pub fn int(v: &Value, name: &str) -> Result<i64, LayerError> {
    v.as_i64().ok_or_else(|| {
        LayerError::Schema(format!("The variable {name} must be an integer, but it is '{}'", v.to_canonical_string()))
    })
}

/// The encoding with the name `name`. Only encodings with 8-bit code units can be used.
pub fn charset(name: &str) -> Result<Charset, LayerError> {
    match Charset::from_name(name) {
        Some(c) if !c.is_bit_packed() => Ok(c),
        Some(_) => Err(LayerError::Processing(format!("The encoding {name} cannot be used for a layer"))),
        None => Err(LayerError::Processing(format!("Unknown encoding '{name}'"))),
    }
}

pub fn encode(cs: Charset, s: &str) -> Result<Vec<u8>, LayerError> {
    let mut out = Vec::new();
    for c in s.chars() {
        if !cs.encode(c, |unit, _| out.push(unit as u8)) {
            return Err(LayerError::Processing(format!("The character '{c}' cannot be encoded in {}", cs.name())));
        }
    }
    Ok(out)
}

/// The error for data that is shorter than a layer needs.
pub fn not_enough(needed: usize, found: usize) -> LayerError {
    LayerError::Processing(format!(
        "Insufficient data for the layer: it needs {needed} bytes, but only {found} are available"
    ))
}
