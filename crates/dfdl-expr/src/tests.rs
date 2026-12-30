//! Tests of compilation and evaluation against a small infoset held in a `Vec`.

use crate::*;
use bigdecimal::BigDecimal;
use dfdl_core::qname::ns;
use std::cell::RefCell;
use std::collections::HashMap;
use std::str::FromStr;

const EX: &str = "urn:ex";

struct MockNode {
    name: QName,
    parent: Option<usize>,
    children: Vec<usize>,
    value: Option<Value>,
    nilled: Option<bool>,
    ty: Option<PrimType>,
}

/// An infoset tree in a vector. Node 0 is the root.
struct Mock {
    nodes: Vec<MockNode>,
    current: Option<usize>,
    vars: HashMap<QName, Value>,
    occurs_index: Option<u64>,
    traces: RefCell<Vec<(String, String)>>,
}

impl Mock {
    fn add(&mut self, parent: Option<usize>, name: QName, value: Option<Value>) -> usize {
        let id = self.nodes.len();
        let ty = value.as_ref().map(Value::prim_type);
        self.nodes.push(MockNode { name, parent, children: Vec::new(), value, nilled: None, ty });
        if let Some(p) = parent {
            self.nodes[p].children.push(id);
        }
        id
    }

    /// ```text
    /// ex:root
    ///   ex:hdr
    ///     ex:len      3
    ///     ex:name     "abc"
    ///   ex:data
    ///     ex:arr      "a", "b", "c"
    ///     ex:idx      2
    ///     ex:ivc      (the current element)
    ///   ex:nil        nilled
    ///   ex:flag       false
    ///   ex:ub         5 (xs:unsignedByte)
    ///   ex:when       2020-02-29T13:01:02.5-05:00
    ///   plain         "no namespace"
    /// ```
    fn new() -> Mock {
        let mut m = Mock {
            nodes: Vec::new(),
            current: None,
            vars: HashMap::new(),
            occurs_index: Some(2),
            traces: RefCell::new(Vec::new()),
        };
        let q = |l: &str| QName::new(EX, l);
        let root = m.add(None, q("root"), None);
        let hdr = m.add(Some(root), q("hdr"), None);
        m.add(Some(hdr), q("len"), Some(Value::int(3)));
        m.add(Some(hdr), q("name"), Some(Value::String("abc".into())));
        let data = m.add(Some(root), q("data"), None);
        for s in ["a", "b", "c"] {
            m.add(Some(data), q("arr"), Some(Value::String(s.into())));
        }
        m.add(Some(data), q("idx"), Some(Value::int(2)));
        let ivc = m.add(Some(data), q("ivc"), None);
        let nil = m.add(Some(root), q("nil"), None);
        m.nodes[nil].nilled = Some(true);
        m.add(Some(root), q("flag"), Some(Value::Boolean(false)));
        let ub = m.add(Some(root), q("ub"), Some(Value::int(5)));
        m.nodes[ub].ty = Some(PrimType::UnsignedByte);
        let when = Value::parse_lexical(PrimType::DateTime, "2020-02-29T13:01:02.5-05:00").unwrap();
        m.add(Some(root), q("when"), Some(when));
        m.add(Some(root), QName::local("plain"), Some(Value::String("no namespace".into())));
        m.current = Some(ivc);
        m.vars.insert(q("v"), Value::int(10));
        m
    }
}

impl Context for Mock {
    type Node = usize;

    fn current(&self) -> Option<usize> {
        self.current
    }
    fn root(&self) -> Option<usize> {
        (!self.nodes.is_empty()).then_some(0)
    }
    fn parent(&self, n: usize) -> Option<usize> {
        self.nodes[n].parent
    }
    fn children(&self, n: usize) -> Vec<usize> {
        self.nodes[n].children.clone()
    }
    fn name(&self, n: usize) -> QName {
        self.nodes[n].name.clone()
    }
    fn value(&self, n: usize) -> Result<Value, ExprError> {
        self.nodes[n].value.clone().ok_or_else(|| ExprError::dynamic(format!("{} has no value", self.nodes[n].name)))
    }
    fn nilled(&self, n: usize) -> Option<bool> {
        self.nodes[n].nilled
    }
    fn variable(&self, name: &QName) -> Result<Value, ExprError> {
        self.vars.get(name).cloned().ok_or_else(|| ExprError::runtime_sde(format!("undefined variable {name}")))
    }
    fn occurs_index(&self) -> Result<u64, ExprError> {
        self.occurs_index.ok_or_else(|| ExprError::runtime_sde("no enclosing array"))
    }
    fn value_length(&self, n: usize, units: LengthUnits) -> Result<u64, ExprError> {
        let len = self.value(n)?.to_canonical_string().len() as u64;
        Ok(if units == LengthUnits::Bits { len * 8 } else { len })
    }
    fn content_length(&self, n: usize, units: LengthUnits) -> Result<u64, ExprError> {
        Ok(self.value_length(n, units)? + 1)
    }
    fn check_constraints(&self, n: usize) -> Result<bool, ExprError> {
        Ok(self.nodes[n].value.is_some())
    }
    fn prim_type(&self, n: usize) -> Option<PrimType> {
        self.nodes[n].ty
    }
    fn trace(&self, label: &str, text: &str) {
        self.traces.borrow_mut().push((label.to_string(), text.to_string()));
    }
}

pub(crate) fn bind_standard_prefixes(s: &mut NamespaceScope) {
    for (prefix, uri) in [("fn", ns::FN), ("xs", ns::XSD), ("dfdl", ns::DFDL), ("dfdlx", ns::DFDLX), ("math", ns::MATH)]
    {
        s.bind(prefix, uri);
    }
}

fn scope() -> NamespaceScope {
    let mut s = NamespaceScope::new();
    s.bind("ex", EX);
    bind_standard_prefixes(&mut s);
    s
}

fn compile_text(text: &str) -> Result<CompiledExpr, ExprError> {
    let s = scope();
    compile(
        text,
        &StaticContext {
            namespaces: &s,
            unqualified_path_step_policy: Default::default(),
            functions: &dfdl_core::ports::Functions::new(),
        },
    )
}

fn eval(text: &str) -> Result<Value, ExprError> {
    compile_text(text)?.evaluate(&Mock::new())
}

fn ok(text: &str) -> Value {
    eval(text).unwrap_or_else(|e| panic!("'{text}' failed: {e}"))
}

/// Evaluates and returns the canonical string of the result.
fn s(text: &str) -> String {
    ok(text).to_canonical_string()
}

fn err(text: &str) -> ExprError {
    match eval(text) {
        Ok(v) => panic!("'{text}' returned {v:?} instead of an error"),
        Err(e) => e,
    }
}

fn dec(s: &str) -> Value {
    Value::Decimal(BigDecimal::from_str(s).unwrap())
}

#[test]
fn literals_and_precedence() {
    assert_eq!(ok("1 + 2 * 3"), Value::int(7));
    assert_eq!(ok("(1 + 2) * 3"), Value::int(9));
    assert_eq!(ok("2 - 3 - 4"), Value::int(-5));
    assert_eq!(ok("-2 * 3"), Value::int(-6));
    assert_eq!(ok("- -2"), Value::int(2));
    assert_eq!(ok("10 idiv 3"), Value::int(3));
    assert_eq!(ok("10 mod 3"), Value::int(1));
    assert_eq!(ok("1 + 2 eq 3 and 4 lt 5"), Value::Boolean(true));
    assert_eq!(ok("1 eq 2 or 3 eq 3 and 4 eq 5"), Value::Boolean(false));
    assert_eq!(ok("'it''s'"), Value::String("it's".into()));
    assert_eq!(ok("\"a\"\"b\""), Value::String("a\"b".into()));
    assert_eq!(ok("1.50"), dec("1.5"));
    assert_eq!(ok("1.5e1"), Value::Double(15.0));
}

#[test]
fn numeric_promotion() {
    assert_eq!(ok("1 + 1.5"), dec("2.5"));
    assert_eq!(ok("1 + 1e0"), Value::Double(2.0));
    assert_eq!(ok("xs:float(1) + 1"), Value::Float(2.0));
    assert_eq!(ok("xs:float(1) + 1e0"), Value::Double(2.0));
    assert_eq!(ok("xs:int(5) div xs:int(2)"), dec("2.5"));
    assert_eq!(ok("(9 * xs:long(5)) div 1600"), dec("0.028125"));
    assert_eq!(s("90.0 div 1234567.0"), "0.0000729000532170388484383593600023328");
    assert_eq!(ok("xs:double(5) div xs:double(0)"), Value::Double(f64::INFINITY));
    assert_eq!(ok("xs:unsignedByte(255) + xs:unsignedByte(1)"), Value::int(256));
    assert_eq!(ok("xs:decimal(10.5) mod xs:decimal(3)"), dec("1.5"));
}

#[test]
fn division_by_zero_is_dynamic() {
    for text in ["xs:int(5) div xs:int(0)", "5 idiv 0", "xs:decimal(5) div 0", "5 mod 0", "xs:double(5) idiv 0"] {
        let e = err(text);
        assert_eq!(e.kind, ExprErrorKind::Dynamic, "{text}");
        assert!(e.message.contains("by zero"), "{text}: {}", e.message);
    }
}

#[test]
fn paths() {
    assert_eq!(ok("../../ex:hdr/ex:len"), Value::int(3));
    assert_eq!(ok("/ex:root/ex:hdr/ex:name"), Value::String("abc".into()));
    assert_eq!(ok("../ex:arr[2]"), Value::String("b".into()));
    assert_eq!(ok("../ex:arr[1 + 2]"), Value::String("c".into()));
    // The predicate is evaluated relative to the current element, not to each `arr`.
    assert_eq!(ok("../ex:arr[../ex:idx]"), Value::String("b".into()));
    assert_eq!(ok("/ex:root/ex:data/ex:arr[/ex:root/ex:data/ex:idx]"), Value::String("b".into()));
    assert_eq!(ok("fn:exists(child::ex:nope) or parent::ex:data/child::ex:idx eq 2"), Value::Boolean(true));
    assert_eq!(ok("fn:local-name(self::ex:ivc)"), Value::String("ivc".into()));
    assert_eq!(ok("fn:local-name(.)"), Value::String("ivc".into()));
    assert_eq!(ok("fn:local-name(.[1])"), Value::String("ivc".into()));
    assert_eq!(ok("fn:local-name(..)"), Value::String("data".into()));
    assert_eq!(ok("fn:local-name(../..)"), Value::String("root".into()));
    assert_eq!(ok("../ex:arr[3]/../ex:idx"), Value::int(2));
    assert_eq!(ok("(../ex:arr)[2]"), Value::String("b".into()));
    assert_eq!(ok("fn:count(../ex:arr)"), Value::int(3));
    assert_eq!(ok("fn:count(/ex:root)"), Value::int(1));
    assert_eq!(ok("fn:count(/ex:root/ex:data/../ex:data/ex:arr)"), Value::int(3));
}

/// XPath has no default prefixes, so the schema must declare the ones that it uses.
#[test]
fn unbound_prefixes() {
    let s = NamespaceScope::new();
    let error = |text: &str| {
        let functions = dfdl_core::ports::Functions::new();
        let sctx =
            StaticContext { namespaces: &s, unqualified_path_step_policy: Default::default(), functions: &functions };
        compile(text, &sctx).unwrap_err().message
    };
    let hint = "add xmlns:fn=\"http://www.w3.org/2005/xpath-functions\"";
    assert!(error("fn:abs(1)").contains(hint));
    assert!(error("../ex:a").ends_with("the path step 'ex:a' is not bound to a namespace"));
    assert!(error("$ex:a").ends_with("the variable '$ex:a' is not bound to a namespace"));
}

#[test]
fn path_errors() {
    // A path to an element that does not exist is a schema definition error (appendix B).
    let e = err("../ex:missing");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    assert!(e.message.contains("../ex:missing"), "{}", e.message);
    let e = err("xs:int(../../ex:hdr/ex:nope) + 1");
    assert!(e.message.contains("../../ex:hdr/ex:nope"), "{}", e.message);
    let e = err("/ex:other/ex:a");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    for (text, idx) in [("../ex:arr[4]", "4"), ("../ex:arr[0]", "0"), ("../ex:arr[-1]", "-1")] {
        let e = err(text);
        assert_eq!(e.kind, ExprErrorKind::RuntimeSde, "{text}");
        assert!(
            e.message.contains(&format!("Value {idx} is out of range for the 'ex:arr' array with length 3")),
            "{}",
            e.message
        );
    }
    let e = err("../ex:arr");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    assert!(e.message.contains("3 items"), "{}", e.message);
    let e = err("../ex:arr['x']");
    assert_eq!(e.kind, ExprErrorKind::Static);
    // A predicate of the wrong type is a type error, which Daffodil reports as an SDE.
    let e = err("../ex:arr[../../ex:hdr/ex:name]");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    // A nilled element has no value.
    assert_eq!(err("../../ex:nil").kind, ExprErrorKind::Dynamic);
}

#[test]
fn existence_tests_allow_missing_elements() {
    assert_eq!(ok("fn:exists(../ex:missing)"), Value::Boolean(false));
    assert_eq!(ok("fn:exists(../ex:arr[10])"), Value::Boolean(false));
    assert_eq!(ok("fn:exists(../ex:arr[3])"), Value::Boolean(true));
    assert_eq!(ok("fn:empty(/ex:IDONOTEXIST)"), Value::Boolean(true));
    assert_eq!(ok("fn:count(../ex:missing)"), Value::int(0));
    assert_eq!(ok("fn:not(../ex:missing)"), Value::Boolean(true));
    assert_eq!(ok("if (fn:exists(../ex:missing)) then 1 else 0"), Value::int(0));
    assert_eq!(ok("fn:count(if (../ex:idx ne 0) then ../ex:arr else ../ex:missing)"), Value::int(3));
    assert_eq!(ok("fn:exists(dfdlx:trace(../ex:missing, 'x'))"), Value::Boolean(false));
}

#[test]
fn unqualified_steps() {
    // `plain` is in no namespace. With a default namespace bound, the default policy
    // matches both the default namespace and no namespace.
    let mut s = scope();
    s.bind("", "urn:default");
    let sctx = StaticContext {
        namespaces: &s,
        unqualified_path_step_policy: UnqualifiedPathStepPolicy::PreferDefaultNamespace,
        functions: &dfdl_core::ports::Functions::new(),
    };
    let c = compile("../../plain", &sctx).unwrap();
    assert_eq!(c.evaluate(&Mock::new()).unwrap(), Value::String("no namespace".into()));
    let sctx = StaticContext {
        namespaces: &s,
        unqualified_path_step_policy: UnqualifiedPathStepPolicy::DefaultNamespace,
        functions: &dfdl_core::ports::Functions::new(),
    };
    let c = compile("../../plain", &sctx).unwrap();
    assert!(c.evaluate(&Mock::new()).is_err());
    // Unprefixed steps do not match elements in a namespace without a default namespace.
    assert!(eval("../idx").is_err());
}

#[test]
fn comparisons() {
    assert_eq!(ok("'a' lt 'b'"), Value::Boolean(true));
    assert_eq!(ok("1 eq 1.0"), Value::Boolean(true));
    assert_eq!(ok("1 eq 1e0"), Value::Boolean(true));
    assert_eq!(ok("../../ex:hdr/ex:len eq 3"), Value::Boolean(true));
    assert_eq!(ok("../../ex:hdr/ex:len ge 3"), Value::Boolean(true));
    assert_eq!(ok("../../ex:hdr/ex:len ne 3"), Value::Boolean(false));
    // DFDL has no general comparisons.
    assert!(err("1 = 1").message.contains("Unsupported operation '='"));
    assert!(err("1 >= 1").message.contains("Unsupported operation '>='"));
    assert_eq!(ok("xs:date('2020-01-02') lt xs:date('2020-01-03')"), Value::Boolean(true));
    assert_eq!(ok("xs:time('10:00:00Z') eq xs:time('11:00:00+01:00')"), Value::Boolean(true));
    assert_eq!(ok("fn:true() gt fn:false()"), Value::Boolean(true));
    assert_eq!(ok("xs:hexBinary('0A') eq xs:hexBinary('0a')"), Value::Boolean(true));
    assert_eq!(ok("xs:double('NaN') ne xs:double('NaN')"), Value::Boolean(true));
    // A string compared with a number is a type error: static if the types are known,
    // dynamic otherwise.
    assert_eq!(err("'a' eq 1").kind, ExprErrorKind::Static);
    let e = err("../../ex:hdr/ex:name eq 1");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    assert!(e.message.contains("Cannot compare"), "{}", e.message);
}

#[test]
fn conditionals_and_booleans() {
    assert_eq!(ok("if (../ex:idx eq 2) then 'two' else 'other'"), Value::String("two".into()));
    assert_eq!(ok("if (fn:false()) then 1 else if (fn:true()) then 2 else 3"), Value::int(2));
    // `or` and `and` evaluate lazily from left to right.
    assert_eq!(ok("fn:true() or 1 div 0"), Value::Boolean(true));
    assert_eq!(ok("fn:false() and 1 div 0"), Value::Boolean(false));
    assert_eq!(ok("fn:not('')"), Value::Boolean(true));
    assert_eq!(ok("fn:not(0.0)"), Value::Boolean(true));
    assert_eq!(ok("fn:not(xs:double('NaN'))"), Value::Boolean(true));
    assert_eq!(ok("fn:boolean('x')"), Value::Boolean(true));
    assert_eq!(ok("fn:not(../ex:arr)"), Value::Boolean(false));
    assert_eq!(ok("fn:not(../../ex:nil)"), Value::Boolean(true));
    assert_eq!(ok("fn:nilled(../../ex:nil)"), Value::Boolean(true));
    assert_eq!(err("fn:not(xs:hexBinary('EFB2'))").kind, ExprErrorKind::Dynamic);
    let c = compile_text("../../ex:flag").unwrap();
    assert!(!c.evaluate_bool(&Mock::new()).unwrap());
    let c = compile_text("../ex:idx").unwrap();
    assert!(c.evaluate_bool(&Mock::new()).unwrap());
    let c = compile_text("../../ex:data").unwrap();
    assert!(c.evaluate_bool(&Mock::new()).unwrap());
}

#[test]
fn variables() {
    assert_eq!(ok("$ex:v + 1"), Value::int(11));
    let e = err("$ex:undefined");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    assert_eq!(err("$nope:v").kind, ExprErrorKind::Static);
}

#[test]
fn string_functions() {
    assert_eq!(s("fn:concat('a', 1, 'b', 0.2, ../ex:idx)"), "a1b0.22");
    assert_eq!(s("concat('a', '', 'b', 'c')"), "abc");
    assert_eq!(s("fn:substring('motor car', 6)"), " car");
    assert_eq!(s("fn:substring('metadata', 4, 3)"), "ada");
    assert_eq!(s("fn:substring('12345', 1.5, 2.6)"), "234");
    assert_eq!(s("fn:substring('12345', 0, 3)"), "12");
    assert_eq!(s("fn:substring('12345', 0.0 div 0E0, 3)"), "");
    assert_eq!(s("fn:substring('12345', -42, 1.0 div 0E0)"), "12345");
    assert_eq!(s("fn:substring('12345', -1.0 div 0E0, 1.0 div 0E0)"), "");
    assert_eq!(ok("fn:string-length('string')"), Value::int(6));
    assert_eq!(ok("fn:string-length('')"), Value::int(0));
    assert_eq!(ok("fn:string-length(../../ex:hdr/ex:name)"), Value::int(3));
    assert_eq!(s("fn:upper-case('TeSt UpPeR')"), "TEST UPPER");
    assert_eq!(s("fn:lower-case('TeSt LoWeR')"), "test lower");
    assert_eq!(ok("fn:contains('Four word test sentence.', 'word')"), Value::Boolean(true));
    assert_eq!(ok("fn:contains('Four word test sentence.', '')"), Value::Boolean(true));
    assert_eq!(ok("fn:starts-with('Four word', 'our')"), Value::Boolean(false));
    assert_eq!(ok("fn:ends-with('Four word', 'word')"), Value::Boolean(true));
    assert_eq!(s("fn:substring-before('Four word test', 'word')"), "Four ");
    assert_eq!(s("fn:substring-before('Four word test', '')"), "");
    assert_eq!(s("fn:substring-after('Four word test', 'word')"), " test");
    assert_eq!(s("fn:substring-after('Four word test', '')"), "Four word test");
    assert_eq!(s("fn:substring-after('Four', 'x')"), "");
    assert_eq!(s("fn:string(../ex:idx)"), "2");
    assert_eq!(s("fn:string(1.5e0)"), "1.5");
    assert_eq!(s("fn:local-name()"), "ivc");
    assert_eq!(s("fn:namespace-uri()"), EX);
    assert_eq!(s("fn:name(..)"), "ex:data");
    assert_eq!(s("fn:local-name(/ex:root/plain)"), "plain");
    assert_eq!(s("fn:namespace-uri(/ex:root/plain)"), "");
}

#[test]
fn numeric_functions() {
    assert_eq!(ok("fn:abs(-9)"), Value::int(9));
    assert_eq!(ok("fn:abs(-1.5)"), dec("1.5"));
    assert_eq!(ok("fn:abs(xs:double(-2))"), Value::Double(2.0));
    assert_eq!(ok("fn:ceiling(4.2)"), dec("5"));
    assert_eq!(ok("fn:ceiling(-4.2)"), dec("-4"));
    assert_eq!(ok("fn:floor(4.2)"), dec("4"));
    assert_eq!(ok("fn:floor(xs:float(-4.2))"), Value::Float(-5.0));
    assert_eq!(ok("fn:round(4.5)"), dec("5"));
    assert_eq!(ok("fn:round(-4.5)"), dec("-4"));
    assert_eq!(ok("fn:round(xs:decimal(0.125))"), dec("0"));
    assert_eq!(ok("fn:round(xs:double(2.5))"), Value::Double(3.0));
    assert_eq!(ok("fn:round(7)"), Value::int(7));
    assert_eq!(ok("fn:round-half-to-even(2.5)"), dec("2"));
    assert_eq!(ok("fn:round-half-to-even(3.5)"), dec("4"));
    assert_eq!(ok("fn:round-half-to-even(3.567812e+3, 2)"), Value::Double(3567.81));
    assert_eq!(ok("fn:round-half-to-even(35612.25, -2)"), dec("35600"));
    assert_eq!(ok("fn:round-half-to-even(12450, -2)"), Value::int(12400));
    assert_eq!(ok("xs:int(fn:round-half-to-even(xs:double(10.5)))"), Value::int(10));
    assert_eq!(ok("math:pow(2, 3)"), Value::Double(8.0));
    assert_eq!(ok("math:pow(-2, -3)"), Value::Double(-0.125));
    assert_eq!(ok("math:pow(0e0, -3)"), Value::Double(f64::INFINITY));
    assert_eq!(err("fn:floor('x')").kind, ExprErrorKind::Static);
    assert_eq!(err("fn:floor(../../ex:hdr/ex:name)").kind, ExprErrorKind::RuntimeSde);
}

#[test]
fn constructors() {
    assert_eq!(ok("xs:int('42')"), Value::int(42));
    assert_eq!(ok("xs:int(45.7)"), Value::int(45));
    assert_eq!(ok("xs:integer(xs:float(45.4))"), Value::int(45));
    assert_eq!(ok("xs:boolean('1')"), Value::Boolean(true));
    assert_eq!(ok("xs:boolean(0)"), Value::Boolean(false));
    assert_eq!(s("xs:string(12)"), "12");
    assert_eq!(s("xs:double('INF')"), "INF");
    assert_eq!(s("xs:date('2020-01-02')"), "2020-01-02");
    assert_eq!(s("xs:dateTime(xs:date('2014-10-23'))"), "2014-10-23T00:00:00");
    assert_eq!(s("xs:dateTime(xs:date('2014-10-23'), xs:time('04:55:30'))"), "2014-10-23T04:55:30");
    assert_eq!(s("fn:dateTime(xs:date('2014-10-23Z'), xs:time('04:55:30'))"), "2014-10-23T04:55:30Z");
    assert_eq!(s("xs:time(xs:dateTime('2014-10-23T08:00:00'))"), "08:00:00");
    assert_eq!(s("xs:hexBinary('0aff')"), "0AFF");
    assert_eq!(ok("xs:unsignedLong(../ex:idx)"), Value::int(2));
    for bad in
        ["xs:unsignedByte(256)", "xs:int('abc')", "xs:dateTime(1)", "xs:date(xs:time('08:00:00'))", "xs:byte(-129)"]
    {
        assert_eq!(err(bad).kind, ExprErrorKind::Dynamic, "{bad}");
    }
}

#[test]
fn dfdl_constructors() {
    assert_eq!(ok("dfdl:byte('x7F')"), Value::int(127));
    assert_eq!(ok("dfdl:byte('  x7F')"), Value::int(127));
    assert_eq!(ok("dfdl:byte(127)"), Value::int(127));
    assert_eq!(ok("dfdl:byte('127')"), Value::int(127));
    assert_eq!(ok("dfdl:unsignedInt('xa1b2c3d4')"), Value::int(2712847316u32));
    assert_eq!(ok("dfdl:unsignedByte('xFF')"), Value::int(255));
    assert_eq!(ok("dfdl:unsignedByte('b0101')"), Value::int(5));
    assert_eq!(ok("dfdl:short('x7FFF  ')"), Value::int(32767));
    assert_eq!(ok("dfdl:unsignedLong('xFFFFFFFFFFFFFFFF')"), Value::Integer("18446744073709551615".parse().unwrap()));
    assert_eq!(ok("dfdl:int(fn:concat('x', xs:string(dfdl:hexBinary(dfdl:int(125)))))"), Value::int(125));
    // Hexadecimal digits are an unsigned magnitude that must fit the type (as in Daffodil).
    let e = err("dfdl:byte('xD0')");
    assert!(e.message.contains("out of range") && e.message.contains("208"), "{}", e.message);
    for bad in
        ["dfdl:byte('x0A3')", "dfdl:byte('xG3')", "dfdl:byte(208)", "dfdl:unsignedInt(-1)", "dfdl:unsignedByte('x100')"]
    {
        assert_eq!(err(bad).kind, ExprErrorKind::Dynamic, "{bad}");
    }
    assert_eq!(err("dfdl:int(dfdl:hexBinary(127))").kind, ExprErrorKind::Static);
    assert_eq!(s("dfdl:hexBinary(xs:unsignedByte(208))"), "D0");
    assert_eq!(s("dfdl:hexBinary(xs:short(208))"), "00D0");
    assert_eq!(s("dfdl:hexBinary(208)"), "00D0");
    assert_eq!(s("dfdl:hexBinary(-2084)"), "F7DC");
    assert_eq!(s("dfdl:hexBinary(xs:integer(32768))"), "00008000");
    assert_eq!(s("dfdl:hexBinary(200000000000000000000)"), "0AD78EBC5AC6200000");
    assert_eq!(s("dfdl:hexBinary('0208')"), "0208");
    assert_eq!(s("dfdl:hexBinary(../../ex:ub)"), "05");
}

#[test]
fn date_time_functions() {
    assert_eq!(ok("fn:year-from-dateTime(../../ex:when)"), Value::int(2020));
    assert_eq!(ok("fn:month-from-dateTime(../../ex:when)"), Value::int(2));
    assert_eq!(ok("fn:day-from-dateTime(../../ex:when)"), Value::int(29));
    assert_eq!(ok("fn:hours-from-dateTime(../../ex:when)"), Value::int(13));
    assert_eq!(ok("fn:minutes-from-dateTime(../../ex:when)"), Value::int(1));
    assert_eq!(ok("fn:seconds-from-dateTime(../../ex:when)"), dec("2.5"));
    assert_eq!(ok("fn:year-from-date(xs:date('2014-11-03'))"), Value::int(2014));
    assert_eq!(ok("fn:seconds-from-time(xs:time('13:25:14'))"), dec("14"));
    assert_eq!(s("dfdl:timeZoneFromDateTime(../../ex:when)"), "-05:00");
    assert_eq!(s("dfdl:timeZoneFromDate(xs:date('1999-05-31'))"), "");
    assert_eq!(s("dfdl:timeZoneFromTime(xs:time('13:20:00Z'))"), "+00:00");
    assert_eq!(err("fn:year-from-date(../../ex:when)").kind, ExprErrorKind::RuntimeSde);
    assert_eq!(err("fn:year-from-date(xs:dateTime('2014-10-23T04:55:30'))").kind, ExprErrorKind::Static);
}

#[test]
fn dfdl_functions() {
    assert_eq!(ok("dfdl:occursIndex()"), Value::int(2));
    assert_eq!(ok("if (dfdl:occursIndex() mod 2 eq 1) then 0 else dfdl:occursIndex()"), Value::int(2));
    assert_eq!(ok("dfdl:valueLength(../../ex:hdr/ex:name, 'bytes')"), Value::int(3));
    assert_eq!(ok("dfdl:valueLength(../../ex:hdr/ex:name, 'bits')"), Value::int(24));
    assert_eq!(ok("dfdl:contentLength(../../ex:hdr/ex:name, 'bytes')"), Value::int(4));
    assert_eq!(ok("dfdl:checkConstraints(../ex:idx)"), Value::Boolean(true));
    assert_eq!(ok("dfdl:checkConstraints(../ex:missing)"), Value::Boolean(false));
    assert_eq!(ok("dfdl:checkRangeInclusive(../ex:idx, 0, 2)"), Value::Boolean(true));
    assert_eq!(ok("dfdl:checkRangeExclusive(../ex:idx, 0, 2)"), Value::Boolean(false));
    assert_eq!(ok("dfdl:testBit(7, 1)"), Value::Boolean(true));
    assert_eq!(ok("dfdl:testBit(5, 2)"), Value::Boolean(false));
    assert_eq!(ok("dfdl:testBit(128, 8)"), Value::Boolean(true));
    let e = err("dfdl:testBit(1301, 1)");
    assert_eq!(e.kind, ExprErrorKind::Dynamic);
    assert!(e.message.contains("1301") && e.message.contains("range"), "{}", e.message);
    assert_eq!(err("dfdl:testBit(1, ../ex:idx - 2)").kind, ExprErrorKind::RuntimeSde);
    assert_eq!(ok("dfdl:setBits(1, 0, 0, 0, 0, 0, 0, 0)"), Value::int(1));
    assert_eq!(ok("dfdl:setBits(0, 1, 0, 0, 0, 0, 0, 0)"), Value::int(2));
    assert_eq!(ok("dfdl:setBits(1, 1, 1, 1, 1, 1, 1, fn:true())"), Value::int(255));
    assert_eq!(s("dfdl:encodeDFDLEntities('100% sure')"), "100%%%SP;sure");
    assert_eq!(s("dfdl:encodeDFDLEntities(dfdl:decodeDFDLEntities('a%HT;b%NUL;%DEL;'))"), "a%HT;b%NUL;%DEL;");
    assert_eq!(s("dfdl:decodeDFDLEntities('a%SP;b')"), "a b");
    assert_eq!(ok("dfdl:containsDFDLEntities('TEST%NL;TEST')"), Value::Boolean(true));
    assert_eq!(ok("dfdl:containsDFDLEntities('TEST')"), Value::Boolean(false));
}

#[test]
fn daffodil_extensions() {
    assert_eq!(ok("dfdlx:bitNot(../../ex:ub)"), Value::int(250));
    assert_eq!(ok("dfdlx:bitNot(xs:int(1))"), Value::int(-2));
    assert_eq!(ok("dfdlx:bitNot(xs:unsignedInt(2))"), Value::int(4294967293u32));
    assert_eq!(ok("dfdlx:bitAnd(xs:byte(1), xs:short(257))"), Value::int(1));
    assert_eq!(ok("dfdlx:bitOr(xs:byte(1), xs:short(256))"), Value::int(257));
    assert_eq!(ok("dfdlx:bitXor(xs:byte(3), xs:short(257))"), Value::int(258));
    assert_eq!(ok("dfdlx:bitAnd(../../ex:ub, 4)"), Value::int(4));
    assert_eq!(ok("dfdlx:leftShift(xs:int(1), 31)"), Value::int(i32::MIN));
    assert_eq!(ok("dfdlx:leftShift(xs:unsignedByte(255), 1)"), Value::int(254));
    assert_eq!(ok("dfdlx:rightShift(xs:int(-8), 1)"), Value::int(-4));
    assert_eq!(err("dfdlx:leftShift(xs:int(2), 32)").kind, ExprErrorKind::Dynamic);
    let e = err("dfdlx:bitAnd(xs:long(1), xs:unsignedLong(1))");
    assert!(e.message.contains("must match in signedness"), "{}", e.message);
    let e = err("dfdlx:leftShift(xs:decimal(1.0), 1)");
    assert!(e.message.contains("xs:unsignedLong or xs:long or a subtype of those"), "{}", e.message);
    assert_eq!(ok("dfdlx:doubleToRawLong(1e0)"), Value::int(0x3FF0000000000000i64));
    assert_eq!(ok("dfdlx:doubleFromRawLong(4607182418800017408)"), Value::Double(1.0));

    let mock = Mock::new();
    let c = compile_text("dfdlx:trace(42, 'answer')").unwrap();
    assert_eq!(c.evaluate(&mock).unwrap(), Value::int(42));
    assert_eq!(mock.traces.borrow().as_slice(), &[("answer".to_string(), "42".to_string())]);
}

#[test]
fn sequence_functions() {
    assert_eq!(ok("fn:exactly-one(../ex:idx)"), Value::int(2));
    assert_eq!(err("fn:exactly-one(../ex:arr)").kind, ExprErrorKind::RuntimeSde);
    assert_eq!(s("fn:data(../ex:arr[1])"), "a");
    // The compiler reports this argument, with the level of its rule.
    assert_eq!(ok("fn:count(.)"), Value::int(1));
}

#[test]
fn errors_and_kinds() {
    let static_cases = [
        "theUnknownPrefix:x",
        "dfdl:notAFunction(1, 2, 3)",
        "fn:count()",
        "fn:substring-before('test')",
        "2.0 + 'cant add this'",
        "ancestor::ex:e4/ex:c1",
        "//ex:a",
        "! ",
        "/invalid!",
        "././.\\/",
        "namespace::*",
        "../ex:string@nil",
    ];
    for c in static_cases {
        let e = compile_text(c).map(|_| ()).unwrap_err();
        assert_eq!(e.kind, ExprErrorKind::Static, "'{c}': {}", e.message);
    }
    let e = err("fn:error('ex:code', 'went wrong')");
    assert_eq!(e.kind, ExprErrorKind::Dynamic);
    assert!(e.message.contains("went wrong"));
    let e = err("2.0 + ../../ex:hdr/ex:name");
    assert_eq!(e.kind, ExprErrorKind::RuntimeSde);
    assert!(e.message.contains("numeric"), "{}", e.message);
}

#[test]
fn constant_folding() {
    let constant = |t: &str| compile_text(t).unwrap().constant_value();
    assert_eq!(constant("6"), Some(Value::int(6)));
    assert_eq!(constant("2 * 3"), Some(Value::int(6)));
    assert_eq!(constant("fn:concat('a', 'b')"), Some(Value::String("ab".into())));
    assert_eq!(constant("if (1 lt 2) then 'x' else 'y'"), Some(Value::String("x".into())));
    assert_eq!(constant("xs:unsignedInt('7')"), Some(Value::int(7)));
    assert_eq!(constant("fn:string-length('abc')"), Some(Value::int(3)));
    assert_eq!(constant("../ex:a"), None);
    assert_eq!(constant("$ex:v"), None);
    assert_eq!(constant("dfdl:occursIndex()"), None);
    assert_eq!(constant("fn:local-name()"), None);
    assert_eq!(constant("dfdlx:trace(1, 'x')"), None);
    assert_eq!(constant("1 div 0"), None);
    let c = compile_text("dfdl:byte(208)").unwrap();
    assert!(matches!(c.constant_result(), Some(Err(_))));
    let c = compile_text("../ex:a").unwrap();
    assert!(c.constant_result().is_none());
}

#[test]
fn properties_with_braces() {
    let s = scope();
    let sctx = StaticContext {
        namespaces: &s,
        unqualified_path_step_policy: Default::default(),
        functions: &dfdl_core::ports::Functions::new(),
    };
    assert!(is_expression("{ ../ex:len }"));
    assert!(is_expression("  {6}"));
    assert!(!is_expression("{{literal"));
    assert!(!is_expression("abc"));
    let c = compile_property("{ 2 * 3 }", &sctx).unwrap();
    assert_eq!(c.constant_value(), Some(Value::int(6)));
    let c = compile_property("{fn:concat(../ex:idx, '}')}", &sctx).unwrap();
    assert_eq!(c.evaluate(&Mock::new()).unwrap(), Value::String("2}".into()));
    assert_eq!(compile_property("{}", &sctx).unwrap_err().kind, ExprErrorKind::Static);
    assert_eq!(compile_property("{ 1", &sctx).unwrap_err().kind, ExprErrorKind::Static);
}

#[test]
fn ast_for_code_generation() {
    let c = compile_text("xs:int(../ex:len) + $ex:v").unwrap();
    let mut paths = Vec::new();
    let mut vars = Vec::new();
    let mut funcs = Vec::new();
    c.ast.walk(&mut |e| match e {
        Expr::Path(p) => paths.push(p.to_string()),
        Expr::Variable(v) => vars.push(v.name.clone()),
        Expr::FunctionCall(f) => funcs.push((f.name.clone(), f.func)),
        _ => {}
    });
    assert_eq!(paths, vec!["../ex:len".to_string()]);
    assert_eq!(vars, vec![QName::new(EX, "v")]);
    assert_eq!(funcs, vec![(QName::new(ns::XSD, "int"), Func::XsConstructor(PrimType::Int))]);
    assert_eq!(c.static_type(), None);
    assert_eq!(compile_text("xs:int(1) div 2").unwrap().static_type(), Some(PrimType::Decimal));
    assert_eq!(compile_text("fn:count(../ex:a) + 1").unwrap().static_type(), Some(PrimType::Integer));
    assert_eq!(compile_text("1 lt 2").unwrap().static_type(), Some(PrimType::Boolean));
}

#[test]
fn look_ahead_arguments() {
    // The mock context has no data, so only the checks of the arguments can succeed.
    assert_eq!(err("dfdlx:lookAhead(500, 13)").kind, ExprErrorKind::RuntimeSde);
    assert!(err("dfdlx:lookAhead(500, 13)").message.contains("513 bits"));
    assert_eq!(err("dfdlx:lookAhead(-1, 8)").kind, ExprErrorKind::RuntimeSde);
    assert_eq!(err("dfdlx:lookAhead(0, 8)").kind, ExprErrorKind::Dynamic);
}

/// A function of the static context: the sum of two xs:int values, or an error for zero.
struct Add;

impl dfdl_core::ports::Function for Add {
    fn name(&self) -> QName {
        QName::new(EX, "add")
    }

    fn parameters(&self) -> &[PrimType] {
        &[PrimType::Int, PrimType::Int]
    }

    fn result(&self) -> PrimType {
        PrimType::Int
    }

    fn call(&self, args: &[Value]) -> Result<Value, String> {
        let (a, b) = (args[0].as_i64().unwrap(), args[1].as_i64().unwrap());
        if a == 0 { Err("zero".into()) } else { Ok(Value::int(a + b)) }
    }
}

fn compile_with_add(text: &str, scope: &NamespaceScope) -> Result<CompiledExpr, ExprError> {
    let mut functions = dfdl_core::ports::Functions::new();
    functions.add(std::sync::Arc::new(Add));
    let sctx =
        StaticContext { namespaces: scope, unqualified_path_step_policy: Default::default(), functions: &functions };
    compile(text, &sctx)
}

#[test]
fn functions_of_the_static_context() {
    let e = compile_with_add("ex:add('40', 2)", &scope()).unwrap();
    assert_eq!(e.static_type(), Some(PrimType::Int));
    assert_eq!(e.constant_value(), Some(Value::int(42)));
    // Without a prefix, the function is in the default namespace.
    let mut s = scope();
    s.bind("", EX);
    assert_eq!(compile_with_add("add(1, 2)", &s).unwrap().constant_value(), Some(Value::int(3)));

    let m = compile_with_add("ex:add(1)", &scope()).unwrap_err().message;
    assert_eq!(m, "The function ex:add requires 2 argument(s), but 1 was given");
    let m = compile_with_add("ex:nope(1)", &scope()).unwrap_err().message;
    assert_eq!(m, "Unsupported function: ex:nope");
    let e = compile_with_add("ex:add(0, 1)", &scope()).unwrap().evaluate(&Mock::new()).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ExprErrorKind::Dynamic, "ex:add: zero"));
    let e = compile_with_add("ex:add('a', 1)", &scope()).unwrap().evaluate(&Mock::new()).unwrap_err();
    assert!(e.message.contains("Cannot convert 'a' to xs:int"), "{}", e.message);
}
