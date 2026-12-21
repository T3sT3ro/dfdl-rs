//! Binary representation of numbers, booleans and calendars (spec 13.7 to 13.10, 13.13).

use crate::Prop;
use dfdl_core::props::{BinaryCalendarRep, BinaryFloatRep, BinaryNumberRep, ByteOrder, CheckPolicy};

#[derive(Clone, Debug)]
pub struct BinaryRep {
    pub byte_order: Prop<ByteOrder>,
    pub number_rep: BinaryNumberRep,
    pub float_rep: BinaryFloatRep,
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
