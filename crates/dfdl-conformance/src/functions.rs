//! The user-defined functions that the tests of Daffodil define in Java and Scala, as
//! fixtures for running these tests.

use dfdl_core::ports::{Function, Functions};
use dfdl_core::{PrimType, QName, Value};
use std::sync::Arc;

const JAVA_STRINGS: &str = "urn:example:com:javaudfs:stringfunctions";
const SCALA_STRINGS: &str = "http://example.com/scala/sudfs";
const SCALA_INTEGERS: &str = "http://example.com/scala/iudfs";
const SCALA_TYPES: &str = "http://example.com/scala/audfs";

/// A function of the tests.
#[derive(Clone, Copy)]
struct Udf {
    ns: &'static str,
    name: &'static str,
    params: &'static [PrimType],
    result: PrimType,
    f: fn(&[Value]) -> Value,
}

impl Function for Udf {
    fn name(&self) -> QName {
        QName::new(self.ns, self.name)
    }

    fn parameters(&self) -> &[PrimType] {
        self.params
    }

    fn result(&self) -> PrimType {
        self.result
    }

    fn call(&self, args: &[Value]) -> Result<Value, String> {
        Ok((self.f)(args))
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn int(v: &Value) -> i32 {
    v.as_i64().unwrap_or_default() as i32
}

/// Returns its argument. The tests have one such function for each type that a parameter
/// can have.
fn same(args: &[Value]) -> Value {
    args[0].clone()
}

/// A function that returns its argument of type `t`.
const fn identity(name: &'static str, t: &'static [PrimType]) -> Udf {
    Udf { ns: SCALA_TYPES, name, params: t, result: t[0], f: same }
}

const STRING: &[PrimType] = &[PrimType::String];
const STRINGS_2: &[PrimType] = &[PrimType::String, PrimType::String];
const INTS_2: &[PrimType] = &[PrimType::Int, PrimType::Int];

const FUNCTIONS: &[Udf] = &[
    Udf {
        ns: JAVA_STRINGS,
        name: "compare",
        params: STRINGS_2,
        result: PrimType::Boolean,
        f: |a| Value::Boolean(s(&a[0]) == s(&a[1])),
    },
    Udf {
        ns: JAVA_STRINGS,
        name: "replace",
        params: &[PrimType::String, PrimType::String, PrimType::String],
        result: PrimType::String,
        f: |a| {
            let (orig, pre, post) = (s(&a[0]), s(&a[1]), s(&a[2]));
            // Java's String.replace, but only if the text is not shorter than the pattern.
            let r = if orig.chars().count() >= pre.chars().count() { orig.replace(pre, post) } else { String::new() };
            Value::String(r)
        },
    },
    Udf {
        ns: SCALA_STRINGS,
        name: "rev-words",
        params: STRINGS_2,
        result: PrimType::String,
        f: |a| {
            let mut words: Vec<&str> = s(&a[0]).split(s(&a[1])).collect();
            words.reverse();
            Value::String(words.join(s(&a[1])))
        },
    },
    Udf {
        ns: SCALA_STRINGS,
        name: "reverse",
        params: STRING,
        result: PrimType::String,
        f: |a| Value::String(s(&a[0]).chars().rev().collect()),
    },
    Udf {
        ns: SCALA_STRINGS,
        name: "sayHello",
        params: &[],
        result: PrimType::String,
        f: |_| Value::String("Hello".into()),
    },
    Udf {
        ns: SCALA_INTEGERS,
        name: "addBoxed",
        params: INTS_2,
        result: PrimType::Int,
        f: |a| Value::int(int(&a[0]).wrapping_add(int(&a[1]))),
    },
    Udf {
        ns: SCALA_INTEGERS,
        name: "addPrimitive",
        params: INTS_2,
        result: PrimType::Int,
        f: |a| Value::int(int(&a[0]).wrapping_add(int(&a[1]))),
    },
    identity("primByteFunc", &[PrimType::Byte]),
    identity("boxedByteFunc", &[PrimType::Byte]),
    identity("primByteArrayFunc", &[PrimType::HexBinary]),
    identity("primShortFunc", &[PrimType::Short]),
    identity("boxedShortFunc", &[PrimType::Short]),
    identity("primLongFunc", &[PrimType::Long]),
    identity("boxedLongFunc", &[PrimType::Long]),
    identity("primDoubleFunc", &[PrimType::Double]),
    identity("boxedDoubleFunc", &[PrimType::Double]),
    identity("primFloatFunc", &[PrimType::Float]),
    identity("boxedFloatFunc", &[PrimType::Float]),
    identity("primBooleanFunc", &[PrimType::Boolean]),
    identity("boxedBooleanFunc", &[PrimType::Boolean]),
    identity("javaBigDecimalFunc", &[PrimType::Decimal]),
    identity("javaBigIntegerFunc", &[PrimType::Integer]),
];

/// The test functions.
pub fn functions() -> Functions {
    let mut f = Functions::new();
    for u in FUNCTIONS {
        f.add(Arc::new(*u));
    }
    f
}
