//! Turns XSD components into IR terms: elements, types and model groups.
//!
//! The DFDL properties of each component are handled by the feature modules in
//! [`crate::features`].

use crate::CompileOptions;
use crate::annotations::{self, PropMap};
use crate::features::{self, common, group, length, nil, occurs, paths, simple, statements};
use crate::props::{ChainLink, PropSet};
use crate::schema_set::{DocId, Global, SchemaSet};
use dfdl_core::props::{LengthKind, LengthUnits, is_allowed_on, is_property};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Check, Diagnostic, Diagnostics, PrimType, QName, SchemaLoc, Value};
use dfdl_ir::{Content, Element, ElementId, Facets, Schema, Term};
use std::sync::Arc;

pub struct Lowerer {
    pub set: SchemaSet,
    pub opts: CompileOptions,
    pub elements: Vec<Option<Element>>,
    pub warnings: Vec<Diagnostic>,
    /// The errors that were found so far, apart from the one that stops the lowering.
    pub errors: Vec<Diagnostic>,
    /// Problems that only matter if the schema is used to unparse.
    pub unparse_problems: Vec<Diagnostic>,
    /// Names of the variables in the order of `Schema::variables`.
    pub variable_ids: Vec<QName>,
    /// Types of the variables in the order of `Schema::variables`.
    pub variable_prims: Vec<dfdl_core::PrimType>,
    /// Global components that are being lowered, to detect recursion.
    stack: Vec<String>,
    /// The elements that are being lowered, innermost last. Expressions of an element and
    /// of the groups in its content are evaluated with the innermost one as context.
    context: Vec<ElementId>,
    /// The expressions found so far, for the static path checks.
    pub exprs: Vec<paths::ExprUse>,
    /// The elements that have dfdlx:parseUnparsePolicy, with its value.
    pub policies: Vec<features::policy::PolicyUse>,
    /// The dfdl:lengthUnits of the length prefix that was lowered last, if its lengthKind is
    /// 'implicit' or 'explicit'.
    pub prefix_units: Option<LengthUnits>,
    /// The dfdl:prefixLengthType types that are being lowered, outermost first.
    pub prefix_types: Vec<QName>,
}

/// One use of an element declaration.
pub struct ElemUse {
    pub decl: Arc<XmlElement>,
    pub decl_doc: DocId,
    pub global: bool,
    /// The `xs:element ref=".."` that refers to a global declaration.
    pub reference: Option<(Arc<XmlElement>, DocId)>,
}

/// The type of an element, after following references.
#[allow(clippy::large_enum_variant)]
pub enum TypeInfo {
    Simple {
        prim: PrimType,
        /// The simple type definitions from the outermost (closest to the element) to the
        /// built-in base, with the document of each.
        chain: Vec<(Arc<XmlElement>, DocId)>,
        facets: Facets,
    },
    Complex {
        def: Arc<XmlElement>,
        doc: DocId,
    },
}

/// Context passed down while lowering.
#[derive(Clone, Copy)]
pub struct Ctx {
    pub hidden: bool,
    /// The element describes a length prefix (dfdl:prefixLengthType).
    pub prefix: bool,
}

impl Lowerer {
    pub fn new(set: SchemaSet, opts: CompileOptions) -> Self {
        Lowerer {
            set,
            opts,
            elements: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
            unparse_problems: Vec::new(),
            variable_ids: Vec::new(),
            variable_prims: Vec::new(),
            stack: Vec::new(),
            context: Vec::new(),
            exprs: Vec::new(),
            policies: Vec::new(),
            prefix_units: None,
            prefix_types: Vec::new(),
        }
    }

    /// Reports a problem that `check` found, with the level of the check.
    pub fn report(&mut self, check: Check, d: Diagnostic) -> Result<(), Diagnostic> {
        self.opts.rules.report(check, d, &mut self.warnings)
    }

    /// The DFDL properties that are written on the component `x`.
    pub fn component_props(&mut self, x: &XmlElement, kind: &str, doc: DocId) -> Result<PropMap, Diagnostic> {
        features::appinfo::check(self, x)?;
        let props = annotations::component_props(x, kind, doc)?;
        for (name, v) in props.iter().filter(|(name, _)| is_property(name) && !is_allowed_on(name, kind)) {
            let m = format!("The property dfdl:{name} does not apply to {}", annotations::describe_xsd(x));
            self.report(Check::MisplacedProperty, Diagnostic::sde(m).with_loc(Some(v.loc.clone())))?;
        }
        Ok(props)
    }

    /// Takes the warnings of `ps`, and the expressions compiled through it, with the current
    /// element as context.
    pub fn record(&mut self, ps: &PropSet) {
        for (from, to) in [(&ps.warnings, &mut self.warnings), (&ps.unparse_problems, &mut self.unparse_problems)] {
            for d in from.borrow_mut().drain(..) {
                if !to.iter().any(|w| w.rule == d.rule && w.message == d.message) {
                    to.push(d);
                }
            }
        }
        let Some(context) = self.context.last().copied() else { return };
        for (expr, loc) in ps.compiled.borrow_mut().drain(..) {
            self.exprs.push(paths::ExprUse { expr, context, loc, what: ps.what.clone() });
        }
    }

    pub fn finish(self, roots: Vec<ElementId>, variables: Vec<dfdl_ir::VariableDef>) -> (Schema, Vec<Diagnostic>) {
        let elements = self.elements.into_iter().map(|e| e.expect("every reserved element is filled")).collect();
        let mut prefixes = std::collections::BTreeMap::new();
        for d in &self.set.docs {
            if let Some(p) = d.xml.root.scope.prefix_for(&d.tns) {
                prefixes.entry(d.tns.clone()).or_insert_with(|| p.to_string());
            }
        }
        (
            Schema {
                elements,
                roots,
                variables,
                tunables: self.opts.tunables,
                rules: self.opts.rules,
                unparse_problems: self.unparse_problems,
                charsets: self.set.charsets.clone(),
                prefixes,
                parse_unparse_policy: Default::default(),
            },
            self.warnings,
        )
    }

    pub fn qname_at(&self, doc: DocId, e: &XmlElement, lexical: &str) -> Result<QName, Diagnostic> {
        self.set.resolve_qname(doc, &e.scope, lexical).map_err(|m| Diagnostic::sde(m).with_loc(Some(e.loc.clone())))
    }

    pub fn lower_root(&mut self, name: &QName) -> Result<ElementId, Diagnostic> {
        let g = self
            .set
            .elements
            .get(name)
            .cloned()
            .ok_or_else(|| Diagnostic::sde(format!("No global element named {name}")))?;
        check_global_branch_key(&g.xml)?;
        self.lower_element(
            ElemUse { decl: g.xml, decl_doc: g.doc, global: true, reference: None },
            Ctx { hidden: false, prefix: false },
        )
    }

    fn enter(&mut self, key: String, e: &XmlElement) -> Result<(), Diagnostic> {
        if self.stack.contains(&key) {
            return Err(Diagnostic::sde(format!("Circular definition through {key}: DFDL does not allow recursion"))
                .with_loc(Some(e.loc.clone())));
        }
        self.stack.push(key);
        Ok(())
    }

    /// The definitions and elements that are being lowered, for [`go_back`](Self::go_back).
    pub fn place(&self) -> (usize, usize) {
        (self.stack.len(), self.context.len())
    }

    /// Goes back to the place where a component was started whose lowering an error stopped.
    pub fn go_back(&mut self, (stack, context): (usize, usize)) {
        self.stack.truncate(stack);
        self.context.truncate(context);
    }

    /// The errors and the warnings of a schema whose lowering `d` stopped.
    pub fn failed(mut self, d: Diagnostic) -> Diagnostics {
        self.errors.retain(|e| *e != d);
        crate::insert_error(&mut self.errors, 0, d);
        Diagnostics(self.errors.into_iter().chain(self.warnings).collect())
    }

    /// The properties of a component; see [`PropSet::combine`].
    pub fn combine(&mut self, chain: Vec<ChainLink>, what: String, loc: SchemaLoc) -> Result<PropSet, Diagnostic> {
        let ps = PropSet::combine(&mut self.set, chain, what, loc, &self.opts)?;
        // A warning can explain an error in the component, so it is kept if there is one.
        self.record(&ps);
        Ok(ps)
    }

    fn leave(&mut self) {
        self.stack.pop();
    }

    /// The element name, with the target namespace if the declaration is qualified.
    fn element_name(&self, u: &ElemUse) -> Result<QName, Diagnostic> {
        let local = u.decl.attr("name").ok_or_else(|| {
            Diagnostic::sde("An element declaration needs a name or a ref").with_loc(Some(u.decl.loc.clone()))
        })?;
        let doc = &self.set.docs[u.decl_doc];
        let qualified = u.global
            || match u.decl.attr("form") {
                Some("qualified") => true,
                Some("unqualified") => false,
                _ => doc.element_form_qualified,
            };
        Ok(QName::new(if qualified { doc.tns.clone() } else { String::new() }, local.trim()))
    }

    pub fn display_name(&self, q: &QName) -> String {
        if q.ns.is_empty() {
            return q.local.clone();
        }
        let p = self.set.docs.first().and_then(|d| d.xml.root.scope.prefix_for(&q.ns).map(str::to_string));
        match p {
            Some(p) => format!("{p}:{}", q.local),
            None => q.local.clone(),
        }
    }

    pub fn lower_element(&mut self, u: ElemUse, ctx: Ctx) -> Result<ElementId, Diagnostic> {
        let name = self.element_name(&u)?;
        let what = if ctx.prefix {
            // The element of a length prefix is named after its type, as `_prefix_<type>`.
            format!("dfdl:prefixLengthType {}", self.display_name(&name).replacen("_prefix_", "", 1))
        } else {
            format!("element {}", self.display_name(&name))
        };
        let loc = u.reference.as_ref().map(|r| r.0.loc.clone()).unwrap_or(u.decl.loc.clone());
        let in_ctx = |d: Diagnostic| d.with_component(what.clone()).with_loc(Some(loc.clone()));

        if u.decl.first(ns::XSD, "complexType").is_some() && u.decl.attr("type").is_some() {
            return Err(in_ctx(Diagnostic::sde("An element cannot have both a type attribute and an anonymous type")));
        }
        let ty = self.element_type(&u).map_err(in_ctx)?;
        let global_key = format!("element {name}");
        if u.global {
            self.enter(global_key, &u.decl)?;
        }

        // Property chain, innermost first: simple types (base first), declaration, reference.
        let mut chain = Vec::new();
        if let TypeInfo::Simple { chain: types, .. } = &ty {
            for (t, d) in types.iter().rev() {
                let what = match t.attr("name") {
                    Some(n) => format!("simpleType {n}"),
                    None => "anonymous simpleType".to_string(),
                };
                chain.push(ChainLink { doc: *d, props: self.component_props(t, "simpleType", *d)?, what });
            }
        }
        chain.push(ChainLink {
            doc: u.decl_doc,
            props: self.component_props(&u.decl, "element", u.decl_doc)?,
            what: what.clone(),
        });
        if let Some((r, d)) = &u.reference {
            chain.push(ChainLink {
                doc: *d,
                props: self.component_props(r, "element", *d)?,
                what: format!("{what} (reference)"),
            });
        }
        let ps = self.combine(chain, what.clone(), loc.clone())?;

        let id = ElementId(self.elements.len() as u32);
        self.elements.push(None);
        self.context.push(id);
        features::policy::record(self, &ps, id)?;

        // Statements from the simple types, the declaration and the reference.
        let mut stmt_sources: Vec<(Arc<XmlElement>, DocId)> = Vec::new();
        if let TypeInfo::Simple { chain, .. } = &ty {
            stmt_sources.extend(chain.iter().rev().cloned());
        }
        stmt_sources.push((u.decl.clone(), u.decl_doc));
        if let Some(r) = &u.reference {
            stmt_sources.push(r.clone());
        }
        let owner = match ty {
            TypeInfo::Simple { .. } => statements::Owner::SimpleElement,
            TypeInfo::Complex { .. } => statements::Owner::ComplexElement,
        };
        let stmts = statements::lower(self, &ps, &stmt_sources, owner)?;

        let ivc = match ps.get("inputValueCalc") {
            Some(v) => Some(ps.expr(v)?),
            None => None,
        };
        let ovc = match ps.get("outputValueCalc") {
            Some(v) => Some(ps.expr(v)?),
            None => None,
        };
        for name in ["inputValueCalc", "outputValueCalc"] {
            if u.global && find_prop(&[Some(&*u.decl)], &[ns::DFDL], name).is_some() {
                let m = format!("dfdl:{name} is not allowed on a global element declaration");
                ps.report(Check::CalculatedElement, ps.sde(m))?;
            }
        }
        if ivc.is_some() && ovc.is_some() {
            return Err(ps.sde("dfdl:inputValueCalc and dfdl:outputValueCalc cannot both be specified"));
        }
        if ivc.is_some() {
            let (x, d) = u.reference.clone().unwrap_or((u.decl.clone(), u.decl_doc));
            let others = without(self.component_props(&x, "element", d)?, "inputValueCalc");
            if let Some(names) = property_names(&others) {
                let m = format!(
                    "An element with dfdl:inputValueCalc cannot have other DFDL properties, but it has {names}"
                );
                ps.report(Check::InputValueCalcProperties, ps.sde(m))?;
            }
        }
        let rep_type = match &ty {
            TypeInfo::Simple { prim, chain, .. } => features::rep_type::lower(self, &ps, chain, *prim)?,
            TypeInfo::Complex { .. } => None,
        };
        if matches!(ty, TypeInfo::Complex { .. }) && ps.get("dfdlx:runtimeProperties").is_some() {
            return Err(ps.sde("dfdlx:runtimeProperties is only valid on simple types"));
        }
        if ctx.prefix {
            // The element is named after the type, as `_prefix_<type>`.
            let ty = self.display_name(&name).replacen("_prefix_", "", 1);
            check_prefix_properties(&ps, &stmts, &ty)?;
            let kind = ps.get("lengthKind").and_then(|v| LengthKind::parse(v.value.trim()));
            self.prefix_units = match kind {
                Some(LengthKind::Implicit | LengthKind::Explicit) => ps.length_units().ok(),
                _ => None,
            };
        }

        let occurs = occurs::lower(self, &ps, u.reference.as_ref().map(|r| &*r.0).unwrap_or(&u.decl), u.global)?;
        // Spec 17: the element must not be optional nor an array.
        if ivc.is_some() && (occurs.min != 1 || occurs.max != Some(1)) {
            return Err(ps.sde("dfdl:inputValueCalc is not allowed on an optional or array element"));
        }
        let nillable = u.decl.attr("nillable").map(str::trim) == Some("true");
        let default = u.decl.attr("default").map(str::to_string);
        let fixed = u.decl.attr("fixed").map(str::to_string);
        if default.is_some() && fixed.is_some() {
            return Err(ps.sde("An element cannot have both a default and a fixed value"));
        }
        // Where dfdl:outputValueCalc is allowed (spec 17).
        if ovc.is_some() {
            if occurs.max != Some(1) {
                return Err(ps.sde("dfdl:outputValueCalc cannot be defined on array elements"));
            }
            if occurs.min == 0 {
                return Err(ps.sde("dfdl:outputValueCalc cannot be defined on optional elements"));
            }
            if matches!(ty, TypeInfo::Complex { .. }) {
                return Err(ps.sde("dfdl:outputValueCalc cannot be defined on complexType elements."));
            }
        }

        // An element with dfdlx:repType is represented by its hidden representation element.
        let has_rep = ivc.is_none() && rep_type.is_none();
        let (content, simple_info) = match ty {
            TypeInfo::Simple { prim, facets, .. } => {
                // A constant number that does not fit the type is a Schema Definition Error.
                // A string is converted from its lexical form when parsing, which can fail
                // with a Parse Error.
                let coercion = self.opts.tunables.allow_expression_result_coercion;
                for e in ivc.iter().chain(&ovc) {
                    check_result_type(&ps, e, prim, coercion)?;
                }
                if let Some(Ok(v)) = ivc.as_ref().and_then(|e| e.constant_result())
                    && !matches!(v, Value::String(_))
                {
                    v.cast_to(prim).map_err(|m| ps.sde(format!("dfdl:inputValueCalc: {m}")))?;
                }
                let st = simple::lower(self, &ps, prim, facets, has_rep)?;
                (None, Some(st))
            }
            TypeInfo::Complex { def, doc } => {
                if ivc.is_some() {
                    return Err(ps.sde("dfdl:inputValueCalc is only allowed on simple elements"));
                }
                if nillable {
                    features::nil::check_complex(&ps)?;
                }
                let key = def.attr("name").map(|n| format!("complexType {n}"));
                if let Some(k) = &key {
                    self.enter(k.clone(), &def)?;
                }
                let term = self.lower_complex_type(&def, doc, ctx)?;
                if key.is_some() {
                    self.leave();
                }
                (Some(term), None)
            }
        };
        let is_simple = simple_info.is_some();
        occurs::check_stop_values(&ps, &occurs, simple_info.as_ref().map(|s| s.prim))?;
        let common = common::lower(self, &ps, what.clone(), stmts, has_rep, simple_info.as_ref())?;
        let floating = common::floating(self, &ps, has_rep)?;
        let length = length::lower(self, &ps, simple_info.as_ref(), has_rep, &common)?;
        if let Some(s) = &simple_info {
            features::binary::check_packed(&ps, s, common.alignment_bits, &length)?;
            features::binary::check_calendar_length(&ps, s, &length)?;
            features::binary::check_float_length(&ps, s, &length)?;
            features::binary::check_boolean_length(&ps, s, &length)?;
            if has_rep {
                features::binary::check_integer_length(&ps, s, &length, &self.opts.tunables)?;
            }
        }
        if let Some(b) = simple_info.as_ref().and_then(|s| s.binary.as_ref())
            && common.bit_order == dfdl_io::BitOrder::LeastSignificantBitFirst
            && b.byte_order.as_const() == Some(&dfdl_core::props::ByteOrder::BigEndian)
            && simple_info.as_ref().is_some_and(|s| s.prim != PrimType::HexBinary)
            && has_rep
        {
            let m = "dfdl:byteOrder 'bigEndian' cannot be used with dfdl:bitOrder 'leastSignificantBitFirst'";
            ps.report(Check::ByteOrderWithBitOrder, ps.sde(m))?;
        }
        if let (Some(t), dfdl_ir::Length::Pattern { .. }) = (&content, &length)
            && let Some(child) = self.binary_child(t)
        {
            let m = format!(
                "Daffodil does not support dfdl:lengthKind 'pattern' on a complex element that has binary content, \
                 such as the element {child}"
            );
            ps.report(Check::PatternWithBinaryChild, ps.sde(m))?;
        }
        // A delimited element must not have a terminator that matches nothing (spec 12.2).
        if matches!(length, dfdl_ir::Length::Delimited)
            && let Some(dfdl_ir::Prop::Const(t)) = &common.markup.terminator
        {
            dfdl_ir::literals::check_delimited_terminator(t).map_err(|m| ps.sde(m))?;
        }
        let nil = if nillable && has_rep { Some(nil::lower(&ps, simple_info.as_ref(), &common.markup)?) } else { None };
        let empty_value_delimiter_policy =
            if has_rep && (common.markup.initiator.is_some() || common.markup.terminator.is_some()) {
                ps.req_enum("emptyValueDelimiterPolicy", dfdl_core::props::DelimiterPolicy::parse)?
            } else {
                dfdl_core::props::DelimiterPolicy::Both
            };
        common::check_delimiter_policy(&ps, "emptyValueDelimiterPolicy", empty_value_delimiter_policy, &common.markup)?;
        if let Some(n) = &nil {
            nil::check_fixed_length(&ps, n, &length)?;
            common::check_delimiter_policy(&ps, "nilValueDelimiterPolicy", n.delimiter_policy, &common.markup)?;
        }
        let empty_is_absent = ps.enum_or(
            "emptyElementParsePolicy",
            dfdl_core::props::EmptyElementParsePolicy::parse,
            dfdl_core::props::EmptyElementParsePolicy::TreatAsEmpty,
        )? == dfdl_core::props::EmptyElementParsePolicy::TreatAsAbsent;

        let content = match (content, simple_info) {
            (Some(t), _) => Content::Complex(t),
            (None, Some(s)) => Content::Simple(s),
            _ => unreachable!(),
        };
        if let Content::Simple(s) = &content {
            for (what, v) in [("default", &default), ("fixed", &fixed)] {
                let Some(v) = v else { continue };
                // The value comes from the expression (spec 17).
                for calc in ["inputValueCalc", "outputValueCalc"] {
                    if ps.get(calc).is_some() {
                        let m = format!("An element with dfdl:{calc} cannot have a {what} value");
                        ps.report(Check::CalculatedElement, ps.sde(m))?;
                    }
                }
                dfdl_core::Value::parse_lexical(s.prim, v).map_err(|m| ps.sde(format!("Invalid {what} value: {m}")))?;
            }
        }
        let _ = is_simple;
        self.record(&ps);
        self.context.pop();
        self.elements[id.0 as usize] = Some(Element {
            id,
            name,
            common,
            occurs,
            nillable,
            nil,
            length,
            content,
            default,
            fixed,
            input_value_calc: ivc,
            output_value_calc: ovc,
            rep_type,
            empty_value_delimiter_policy,
            empty_is_absent,
            floating,
            hidden: ctx.hidden,
        });
        if u.global {
            self.leave();
        }
        Ok(id)
    }

    /// The name of the first element in `t`, at any depth, that has a binary representation.
    fn binary_child(&self, t: &Term) -> Option<String> {
        match t {
            Term::Element(id) => {
                let e = self.elements.get(id.0 as usize)?.as_ref()?;
                match &e.content {
                    Content::Simple(s) => {
                        (s.binary.is_some() && e.input_value_calc.is_none()).then(|| self.display_name(&e.name))
                    }
                    Content::Complex(t) => self.binary_child(t),
                }
            }
            Term::Sequence(s) => s.children.iter().find_map(|c| self.binary_child(c)),
            Term::Choice(c) => c.branches.iter().find_map(|c| self.binary_child(c)),
        }
    }

    /// Resolves the type of an element use.
    fn element_type(&mut self, u: &ElemUse) -> Result<TypeInfo, Diagnostic> {
        if let Some(t) = u.decl.attr("type") {
            let q = self.qname_at(u.decl_doc, &u.decl, t)?;
            return self.named_type(&q, t, &u.decl);
        }
        if let Some(st) = u.decl.first(ns::XSD, "simpleType") {
            return self.simple_type_chain(Arc::new(st.clone()), u.decl_doc);
        }
        if let Some(ct) = u.decl.first(ns::XSD, "complexType") {
            return Ok(TypeInfo::Complex { def: Arc::new(ct.clone()), doc: u.decl_doc });
        }
        Err(Diagnostic::sde("The element has no type; DFDL requires a simple or complex type")
            .with_loc(Some(u.decl.loc.clone())))
    }

    /// The type that `q`, written as `lexical`, names.
    fn named_type(&mut self, q: &QName, lexical: &str, at: &XmlElement) -> Result<TypeInfo, Diagnostic> {
        if q.ns == ns::XSD {
            let prim = PrimType::from_xsd_name(&q.local)
                .ok_or_else(|| unsupported_xsd_type(q, lexical).with_loc(Some(at.loc.clone())))?;
            return Ok(TypeInfo::Simple { prim, chain: Vec::new(), facets: Facets::default() });
        }
        if let Some(g) = self.set.simple_types.get(q).cloned() {
            return self.simple_type_chain(g.xml, g.doc);
        }
        if let Some(g) = self.set.complex_types.get(q).cloned() {
            return Ok(TypeInfo::Complex { def: g.xml, doc: g.doc });
        }
        Err(Diagnostic::sde(format!("No type definition was found for '{}' ({q})", lexical.trim()))
            .with_loc(Some(at.loc.clone())))
    }

    /// Follows xs:restriction bases down to a built-in type, collecting facets.
    pub fn simple_type_chain(&mut self, st: Arc<XmlElement>, doc: DocId) -> Result<TypeInfo, Diagnostic> {
        self.simple_type_chain_at(st, doc, 0)
    }

    /// `simple_type_chain` for a type that is `depth` union members deep.
    fn simple_type_chain_at(&mut self, st: Arc<XmlElement>, doc: DocId, depth: usize) -> Result<TypeInfo, Diagnostic> {
        let mut chain = Vec::new();
        let mut union_members = Vec::new();
        let mut cur = (st, doc);
        let mut facet_levels = Vec::new();
        let prim = loop {
            if chain.len() > 64 {
                return Err(
                    Diagnostic::sde("Simple type derivation is too deep or circular").with_loc(Some(cur.0.loc.clone()))
                );
            }
            chain.push(cur.clone());
            let (t, d) = cur.clone();
            if let Some(u) = t.first(ns::XSD, "union") {
                let (prim, members) = self.union_members(u, d, depth)?;
                union_members = members;
                break prim;
            }
            if t.first(ns::XSD, "list").is_some() {
                return Err(Diagnostic::sde("xs:list is not allowed in DFDL schemas").with_loc(Some(t.loc.clone())));
            }
            let r = t
                .first(ns::XSD, "restriction")
                .ok_or_else(|| Diagnostic::sde("A simple type must be a restriction").with_loc(Some(t.loc.clone())))?;
            facet_levels.push(r.clone());
            if let Some(base) = r.attr("base") {
                let q = self.qname_at(d, r, base)?;
                if q.ns == ns::XSD {
                    break PrimType::from_xsd_name(&q.local)
                        .ok_or_else(|| unsupported_xsd_type(&q, base).with_loc(Some(r.loc.clone())))?;
                }
                let g: Global = self.set.simple_types.get(&q).cloned().ok_or_else(|| {
                    Diagnostic::sde(format!("No simple type definition was found for '{}' ({q})", base.trim()))
                        .with_loc(Some(r.loc.clone()))
                })?;
                cur = (g.xml, g.doc);
            } else if let Some(inner) = r.first(ns::XSD, "simpleType") {
                cur = (Arc::new(inner.clone()), d);
            } else {
                return Err(Diagnostic::sde("xs:restriction needs a base").with_loc(Some(r.loc.clone())));
            }
        };
        for side in ["max", "min"] {
            let has = |bound: &str| facet_levels.iter().any(|r| r.first(ns::XSD, &format!("{side}{bound}")).is_some());
            if has("Inclusive") && has("Exclusive") {
                let m = format!(
                    "Daffodil does not support {side}Inclusive and {side}Exclusive in the same chain of derived types"
                );
                self.report(Check::InclusiveWithExclusive, Diagnostic::sde(m).with_loc(Some(chain[0].0.loc.clone())))?;
            }
        }
        let mut facets = simple::collect_facets(&facet_levels, prim, self.opts.tunables.invalid_restriction_policy)?;
        facets.union_members = union_members;
        Ok(TypeInfo::Simple { prim, chain, facets })
    }

    /// The built-in type of a union and the facets of its members. The members must derive
    /// from the same built-in type (spec 5.1).
    fn union_members(
        &mut self,
        u: &XmlElement,
        doc: DocId,
        depth: usize,
    ) -> Result<(PrimType, Vec<Facets>), Diagnostic> {
        if depth > 16 {
            return Err(
                Diagnostic::sde("Union member types are nested too deep or circular").with_loc(Some(u.loc.clone()))
            );
        }
        let mut members = Vec::new();
        for name in u.attr("memberTypes").unwrap_or("").split_whitespace() {
            let q = self.qname_at(doc, u, name)?;
            members.push(if q.ns == ns::XSD {
                self.named_type(&q, name, u)?
            } else {
                let g: Global = self.set.simple_types.get(&q).cloned().ok_or_else(|| {
                    Diagnostic::sde(format!("No simple type definition was found for '{name}' ({q})"))
                        .with_loc(Some(u.loc.clone()))
                })?;
                self.simple_type_chain_at(g.xml, g.doc, depth + 1)?
            });
        }
        for st in u.elements_named(ns::XSD, "simpleType") {
            members.push(self.simple_type_chain_at(Arc::new(st.clone()), doc, depth + 1)?);
        }
        let mut prim = None;
        let mut facets = Vec::new();
        for m in members {
            let TypeInfo::Simple { prim: p, facets: f, .. } = m else { unreachable!("union members are simple types") };
            if prim.is_some_and(|q| q != p) {
                return Err(Diagnostic::sde("The member types of a union must derive from the same simple type")
                    .with_loc(Some(u.loc.clone())));
            }
            prim = Some(p);
            facets.push(f);
        }
        let prim = prim.ok_or_else(|| Diagnostic::sde("A union needs member types").with_loc(Some(u.loc.clone())))?;
        Ok((prim, facets))
    }

    fn lower_complex_type(&mut self, ct: &XmlElement, doc: DocId, ctx: Ctx) -> Result<Term, Diagnostic> {
        if ct.attr("mixed") == Some("true") {
            return Err(Diagnostic::sde("Mixed content is not allowed in DFDL schemas").with_loc(Some(ct.loc.clone())));
        }
        let mut groups = Vec::new();
        for c in ct.elements() {
            match (c.name.ns.as_str(), c.name.local.as_str()) {
                (ns::XSD, "sequence" | "choice" | "group") => groups.push(c),
                (ns::XSD, "annotation") => {}
                (ns::XSD, "attribute" | "attributeGroup" | "anyAttribute") => {
                    return Err(
                        Diagnostic::sde("Attributes are not allowed in DFDL schemas").with_loc(Some(c.loc.clone()))
                    );
                }
                (ns::XSD, other) => {
                    return Err(Diagnostic::sde(format!("xs:{other} is not supported in a DFDL complex type"))
                        .with_loc(Some(c.loc.clone())));
                }
                _ => {}
            }
        }
        match groups.as_slice() {
            // To XML Schema, the sequence is empty, and an empty sequence cannot be the content
            // model of a complex type (spec 14.4).
            [g] if g.is(ns::XSD, "sequence")
                && let Some(h) =
                    g.attr_ns(ns::DFDL, "hiddenGroupRef").map(str::to_string).or_else(|| hidden_ref_long_form(g)) =>
            {
                self.qname_at(doc, g, &h)?;
                Err(Diagnostic::sde(
                    "A sequence with dfdl:hiddenGroupRef cannot be the content model of a complex type, because it \
                     has no children. Put it in a sequence with other children",
                )
                .with_loc(Some(g.loc.clone())))
            }
            [g] => {
                if g.is(ns::XSD, "sequence") && !g.elements().any(|c| !c.is(ns::XSD, "annotation")) {
                    let m = "The content model of a complex type is an empty sequence, which has no effective content \
                             in XML Schema";
                    self.report(Check::EmptyContentModel, Diagnostic::sde(m).with_loc(Some(g.loc.clone())))?;
                }
                Ok(self.lower_term(g, doc, ctx)?.0)
            }
            [] => Err(Diagnostic::sde("A complex type must contain a sequence, choice or group reference")
                .with_loc(Some(ct.loc.clone()))),
            _ => Err(Diagnostic::sde("A complex type can contain only one model group").with_loc(Some(ct.loc.clone()))),
        }
    }

    /// Lowers a member of a model group. Also returns the branch keys of the member.
    pub fn lower_term(&mut self, x: &XmlElement, doc: DocId, ctx: Ctx) -> Result<(Term, BranchKey), Diagnostic> {
        match (x.name.ns.as_str(), x.name.local.as_str()) {
            (ns::XSD, "element") => {
                let u = if let Some(r) = x.attr("ref") {
                    let q = self.qname_at(doc, x, r)?;
                    let g = self.set.elements.get(&q).cloned().ok_or_else(|| {
                        Diagnostic::sde(format!("Referenced element {q} was not found")).with_loc(Some(x.loc.clone()))
                    })?;
                    ElemUse { decl: g.xml, decl_doc: g.doc, global: true, reference: Some((Arc::new(x.clone()), doc)) }
                } else {
                    ElemUse { decl: Arc::new(x.clone()), decl_doc: doc, global: false, reference: None }
                };
                // Spec 15.1: the key of a referenced element is on the reference.
                if u.global {
                    check_global_branch_key(&u.decl)?;
                }
                let key = branch_key(&[u.reference.as_ref().map(|r| &*r.0), Some(&*u.decl)]);
                let id = self.lower_element(u, ctx)?;
                Ok((Term::Element(id), key))
            }
            (ns::XSD, "sequence") => {
                if let Some(h) =
                    x.attr_ns(ns::DFDL, "hiddenGroupRef").map(str::to_string).or_else(|| hidden_ref_long_form(x))
                {
                    if x.has_element_children() && x.elements().any(|c| !c.is(ns::XSD, "annotation")) {
                        return Err(Diagnostic::sde("A sequence with dfdl:hiddenGroupRef must be empty")
                            .with_loc(Some(x.loc.clone())));
                    }
                    let q = self.qname_at(doc, x, &h)?;
                    let g = self.global_group(&q, x)?;
                    let key = format!("group {q}");
                    self.enter(key, x)?;
                    let inner = group_model(&g.xml)?;
                    let props = without(self.component_props(x, "sequence", doc)?, "hiddenGroupRef");
                    // Spec 14.5: the sequence cannot have other DFDL properties.
                    if let Some(names) = property_names(&props) {
                        let m = format!(
                            "A sequence with dfdl:hiddenGroupRef cannot have other DFDL properties, but it has {names}"
                        );
                        self.report(Check::HiddenGroupProperties, Diagnostic::sde(m).with_loc(Some(x.loc.clone())))?;
                    }
                    // The other properties have no effect.
                    let outer =
                        ChainLink { doc, props: PropMap::new(), what: "sequence (hidden group reference)".into() };
                    let t = group::lower_model_group(
                        self,
                        inner,
                        g.doc,
                        vec![outer],
                        None,
                        Ctx { hidden: true, prefix: false },
                        true,
                    )?;
                    group::check_hidden(self, &t, false)
                        .map_err(|m| Diagnostic::sde(m).with_loc(Some(x.loc.clone())))?;
                    self.leave();
                    return Ok((t, branch_key(&[Some(x)])));
                }
                let t = group::lower_model_group(self, x, doc, Vec::new(), None, ctx, false)?;
                Ok((t, branch_key(&[Some(x)])))
            }
            (ns::XSD, "choice") => {
                let t = group::lower_model_group(self, x, doc, Vec::new(), None, ctx, false)?;
                Ok((t, branch_key(&[Some(x)])))
            }
            (ns::XSD, "group") => {
                let r = x
                    .attr("ref")
                    .ok_or_else(|| Diagnostic::sde("A local xs:group needs a ref").with_loc(Some(x.loc.clone())))?;
                let q = self.qname_at(doc, x, r)?;
                let g = self.global_group(&q, x)?;
                let key = format!("group {q}");
                self.enter(key, x)?;
                let inner = group_model(&g.xml)?;
                let outer = ChainLink {
                    doc,
                    props: self.component_props(x, "group", doc)?,
                    what: format!("group reference {r}"),
                };
                let reference = Some((Arc::new(x.clone()), doc));
                let t = group::lower_model_group(self, inner, g.doc, vec![outer], reference, ctx, false)?;
                self.leave();
                Ok((t, branch_key(&[Some(x)])))
            }
            (ns::XSD, "any") => {
                Err(Diagnostic::sde("xs:any is not allowed in DFDL schemas").with_loc(Some(x.loc.clone())))
            }
            (ns::XSD, other) => {
                Err(Diagnostic::sde(format!("xs:{other} is not allowed in a model group"))
                    .with_loc(Some(x.loc.clone())))
            }
            _ => Err(Diagnostic::sde(format!("Unexpected element {} in a model group", x.name))
                .with_loc(Some(x.loc.clone()))),
        }
    }

    fn global_group(&self, q: &QName, at: &XmlElement) -> Result<Global, Diagnostic> {
        self.set.groups.get(q).cloned().ok_or_else(|| {
            Diagnostic::sde(format!("The referenced group definition {q} was not found")).with_loc(Some(at.loc.clone()))
        })
    }
}

fn without(mut m: annotations::PropMap, k: &str) -> annotations::PropMap {
    m.remove(k);
    m
}

fn hidden_ref_long_form(x: &XmlElement) -> Option<String> {
    for a in annotations::dfdl_annotation_elements(x) {
        if a.name.local == "sequence" {
            if let Some(v) = a.attr("hiddenGroupRef") {
                return Some(v.to_string());
            }
            for p in a.elements_named(ns::DFDL, "property") {
                if p.attr("name") == Some("hiddenGroupRef") {
                    return Some(p.text());
                }
            }
        }
    }
    None
}

/// The sequence or choice inside a global xs:group.
fn group_model(g: &XmlElement) -> Result<&XmlElement, Diagnostic> {
    let m = g.elements().find(|c| c.is(ns::XSD, "sequence") || c.is(ns::XSD, "choice")).ok_or_else(|| {
        Diagnostic::sde("A global group must contain a sequence or a choice").with_loc(Some(g.loc.clone()))
    })?;
    // Spec 15.1: the key of a group is on the group reference.
    if find_prop(&[Some(m)], &[ns::DFDL], "choiceBranchKey").is_some() {
        return Err(Diagnostic::sde(
            "dfdl:choiceBranchKey cannot be specified on a sequence or choice that is the child of a global group \
             definition. Put it on the group reference instead",
        )
        .with_loc(Some(m.loc.clone())));
    }
    // A group reference cannot carry dfdl:hiddenGroupRef (spec 14.5).
    if m.attr_ns(ns::DFDL, "hiddenGroupRef").is_some() || hidden_ref_long_form(m).is_some() {
        return Err(Diagnostic::sde(
            "The model group of a group definition cannot be a sequence with dfdl:hiddenGroupRef",
        )
        .with_loc(Some(m.loc.clone())));
    }
    Ok(m)
}

/// The keys that select a member of a choice with dfdl:choiceDispatchKey.
#[derive(Clone, Debug, Default)]
pub struct BranchKey {
    /// dfdl:choiceBranchKey.
    pub keys: Option<String>,
    /// dfdlx:choiceBranchKeyRanges, a Daffodil extension.
    pub ranges: Option<String>,
}

/// Finds the branch keys in short or long form on the first of the given components that
/// has them.
fn branch_key(sources: &[Option<&XmlElement>]) -> BranchKey {
    BranchKey {
        keys: find_prop(sources, &[ns::DFDL], "choiceBranchKey"),
        ranges: find_prop(sources, &[ns::DFDLX, ns::DAF], "choiceBranchKeyRanges"),
    }
}

/// Finds a property of a namespace in `namespaces` on the given components.
fn find_prop(sources: &[Option<&XmlElement>], namespaces: &[&str], name: &str) -> Option<String> {
    let extension = namespaces[0] != ns::DFDL;
    for s in sources.iter().flatten() {
        if let Some(v) = namespaces.iter().find_map(|n| s.attr_ns(n, name)) {
            return Some(v.to_string());
        }
        for a in annotations::dfdl_annotation_elements(s) {
            // DFDL properties are unqualified attributes of a DFDL annotation element, and
            // extension properties are qualified.
            let v = if extension { namespaces.iter().find_map(|n| a.attr_ns(n, name)) } else { a.attr(name) };
            if let Some(v) = v {
                return Some(v.to_string());
            }
            for p in namespaces.iter().flat_map(|n| a.elements_named(n, "property")) {
                if p.attr("name") == Some(name) {
                    return Some(p.text());
                }
            }
        }
    }
    None
}

/// The properties that the type of a length prefix must not have (spec 12.3.4, Table 20).
fn check_prefix_properties(ps: &PropSet, stmts: &dfdl_ir::Statements, ty: &str) -> Result<(), Diagnostic> {
    let value = |name: &str| ps.get(name).map(|v| v.value.trim().to_string());
    let forbidden = [
        (value("outputValueCalc").is_some(), "dfdl:outputValueCalc"),
        (ps.is_expression("length"), "a dfdl:length that is an expression"),
        (value("initiator").is_some_and(|v| !v.is_empty()), "a dfdl:initiator"),
        (value("terminator").is_some_and(|v| !v.is_empty()), "a dfdl:terminator"),
        (value("alignment").is_some_and(|v| v != "1"), "a dfdl:alignment other than 1"),
        (value("leadingSkip").is_some_and(|v| v != "0"), "a dfdl:leadingSkip other than 0"),
        (value("trailingSkip").is_some_and(|v| v != "0"), "a dfdl:trailingSkip other than 0"),
        (
            !(stmts.asserts.is_empty() && stmts.discriminators.is_empty() && stmts.set_variables.is_empty()),
            "a dfdl:assert, dfdl:discriminator or dfdl:setVariable",
        ),
    ];
    match forbidden.iter().find(|(has, _)| *has) {
        Some((_, what)) => Err(ps.sde(format!("dfdl:prefixLengthType {ty} must not have {what}"))),
        None => Ok(()),
    }
}

/// Spec 15.1: the branch key of a global element is on the references to it.
fn check_global_branch_key(e: &XmlElement) -> Result<(), Diagnostic> {
    match find_prop(&[Some(e)], &[ns::DFDL], "choiceBranchKey") {
        Some(_) => Err(Diagnostic::sde(
            "dfdl:choiceBranchKey cannot be specified on a global element. Put it on the element reference instead",
        )
        .with_loc(Some(e.loc.clone()))),
        None => Ok(()),
    }
}

/// The names of properties as users write them, or `None` if there are none.
fn property_names(props: &PropMap) -> Option<String> {
    let names: Vec<String> =
        props.keys().map(|k| if k.contains(':') { k.clone() } else { format!("dfdl:{k}") }).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// The result type of dfdl:inputValueCalc and dfdl:outputValueCalc must conform to the
/// type of the element (spec 17). Like XPath 2.0 (Appendix B.1), an integer can be used for
/// any number, a decimal or float is promoted to a float or double, and an xs:anyURI to a
/// string, but no number is narrowed. Integers of other integer types are checked for their
/// range when they are used, and strings are converted from their lexical form. Without
/// `coercion` (Daffodil's tunable allowExpressionResultCoercion), only integer types can be
/// used for each other.
fn check_result_type(
    ps: &PropSet,
    e: &dfdl_expr::CompiledExpr,
    prim: PrimType,
    coercion: bool,
) -> Result<(), Diagnostic> {
    let Some(from) = e.static_type() else { return Ok(()) };
    let ok = from == prim
        || match from {
            f if f.is_integer() && prim.is_integer() => true,
            _ if !coercion => false,
            f if f.is_integer() => prim.is_numeric(),
            PrimType::Decimal => matches!(prim, PrimType::Float | PrimType::Double),
            PrimType::Float => prim == PrimType::Double,
            PrimType::String => true,
            PrimType::AnyUri => prim == PrimType::String,
            _ => false,
        };
    if ok {
        return Ok(());
    }
    let (from, to) = (from.xsd_name(), prim.xsd_name());
    Err(ps.sde(format!(
        "The result type xs:{from} of the expression '{}' does not conform to the type xs:{to} of the element. \
         Cast the result, for example with xs:{to}(...)",
        e.source.trim()
    )))
}

/// The error for a name in the XML Schema namespace that is not a built-in type of DFDL.
fn unsupported_xsd_type(q: &QName, lexical: &str) -> Diagnostic {
    Diagnostic::sde(format!(
        "No type definition was found for '{}': xs:{} is not a built-in type that DFDL supports",
        lexical.trim(),
        q.local
    ))
}
