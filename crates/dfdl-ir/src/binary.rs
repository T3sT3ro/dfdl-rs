//! Binary representation of numbers, booleans and calendars (spec 13.7 to 13.10, 13.13).

use crate::{Prop, Tunables};
use dfdl_core::PrimType;
use dfdl_core::props::{BinaryCalendarRep, BinaryFloatRep, BinaryNumberRep, ByteOrder, CheckPolicy};

#[derive(Clone, Debug)]
pub struct BinaryRep {
    pub byte_order: Prop<ByteOrder>,
    pub number_rep: BinaryNumberRep,
    pub float_rep: Prop<BinaryFloatRep>,
    /// dfdl:binaryDecimalVirtualPoint.
    pub decimal_virtual_point: i32,
    /// dfdl:decimalSigned: a binary xs:decimal can be negative.
    pub decimal_signed: bool,
    /// dfdl:binaryPackedSignCodes: positive, negative, unsigned and zero sign nibbles.
    pub packed_sign_codes: PackedSignCodes,
    pub number_check: CheckPolicy,
    /// dfdl:binaryBooleanTrueRep; `None` means any value other than the false value.
    pub boolean_true: Option<u64>,
    pub boolean_false: u64,
    pub calendar_rep: Option<BinaryCalendarRep>,
    /// dfdl:binaryCalendarEpoch in lexical form.
    pub calendar_epoch: Option<String>,
}

impl BinaryRep {
    /// True if a number of the type `prim` can be negative.
    pub fn is_signed(&self, prim: PrimType) -> bool {
        if prim == PrimType::Decimal { self.decimal_signed } else { !prim.is_unsigned() }
    }

    /// Checks the length of a base-2 number of the type `prim` (spec 12.3.7.2.1, Table 23).
    pub fn check_number_length(&self, prim: PrimType, bits: u64, tunables: &Tunables) -> Result<(), String> {
        let signed = self.is_signed(prim);
        if bits == 0 || (signed && bits == 1 && !tunables.allow_signed_integer_length_1_bit) {
            let (sign, min) = if signed { ("signed", 2) } else { ("unsigned", 1) };
            let kind = if prim == PrimType::Decimal { "number" } else { "integer" };
            return Err(format!(
                "Minimum length for {sign} binary {kind} is {min} bit(s), number of bits {bits} out of range"
            ));
        }
        let max = prim.fixed_bits().map(u64::from).or(tunables.max_binary_number_length_in_bits);
        match max {
            Some(max) if bits > max => {
                Err(format!("Number of bits {bits} out of range, must be between 1 and {max} bits"))
            }
            _ => Ok(()),
        }
    }
}

/// Accepted sign nibbles of packed decimals (spec 13.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedSignCodes {
    pub positive: Vec<u8>,
    pub negative: Vec<u8>,
    pub unsigned: Vec<u8>,
    pub zero_sign: Vec<u8>,
}

impl Default for PackedSignCodes {
    fn default() -> Self {
        // "C D F C" is the default value of dfdl:binaryPackedSignCodes.
        PackedSignCodes { positive: vec![0xC], negative: vec![0xD], unsigned: vec![0xF], zero_sign: vec![0xC] }
    }
}
