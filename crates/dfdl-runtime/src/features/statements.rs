//! Assertions, discriminators and variables (spec 7.3 to 7.7, 9.5).

use crate::expr_ctx::{self, NodeRef};
use crate::features::markup::{TextCtx, char_at, content_char};
use crate::state::{PErr, PResult, PState, Pou, VarInstance};
use dfdl_core::props::FailureType;
use dfdl_core::{Check, DiagKind, Diagnostic, QName, Value};
use dfdl_expr::ExprError;
use dfdl_ir::regex::DfdlRegex;
use dfdl_ir::statements::{Assertion, Test};
use dfdl_ir::{Prop, Statements, VariableId};

fn find_variable(st: &PState<'_>, name: &QName) -> Option<VariableId> {
    st.schema.variable(name).or_else(|| {
        // Variables referenced with a prefix that maps to another namespace than the
        // defining schema are still found by local name when that is unique.
        let mut it = st.schema.variables.iter().enumerate().filter(|(_, v)| v.name.local == name.local);
        match (it.next(), it.next()) {
            (Some((i, _)), None) => Some(VariableId(i as u32)),
            _ => None,
        }
    })
}

fn lexical_value(
    st: &PState<'_>,
    var: VariableId,
    p: &Prop<String>,
    current: Option<NodeRef>,
) -> Result<Value, ExprError> {
    let def = &st.schema.variables[var.0 as usize];
    match p {
        Prop::Const(s) => Value::parse_lexical(def.prim, s).map_err(ExprError::runtime_sde),
        Prop::Expr(e) => {
            let ctx = expr_ctx::ExprCtx { st, current };
            let v = e.evaluate(&ctx)?;
            v.cast_to(def.prim).map_err(ExprError::dynamic)
        }
    }
}

/// Reads a variable for an expression (spec 7.7.1). Reading fixes the value: a later
/// dfdl:setVariable of the same instance is an error.
pub fn read_variable(st: &PState<'_>, name: &QName) -> Result<Value, ExprError> {
    let id = find_variable(st, name).ok_or_else(|| ExprError::static_err(format!("Undefined variable: {name}")))?;
    read_variable_id(st, id)
}

/// Reads the variable `id`, like [`read_variable`].
pub fn read_variable_id(st: &PState<'_>, id: VariableId) -> Result<Value, ExprError> {
    let i = id.0 as usize;
    let name = &st.schema.variables[i].name;
    let dir = st.schema.variables[i].direction;
    if !dir.applies(st.unparsing) {
        let doing = if st.unparsing { "unparsing" } else { "parsing" };
        return Err(ExprError::runtime_sde(format!(
            "Attempting to read variable {name}, which is marked as {} with dfdlx:direction, during {doing}",
            dir.name()
        )));
    }
    let current = st.vars.borrow().stacks[i].last().cloned().unwrap_or_default();
    if current.unknown {
        let ctx = expr_ctx::ExprCtx { st, current: None };
        return Err(ctx.not_yet(format!("The value of variable {name} is not known yet")));
    }
    let value = match current.value {
        Some(v) => v,
        None => {
            let def = &st.schema.variables[i];
            let default = def.default.clone().ok_or_else(|| {
                ExprError::runtime_sde(format!(
                    "Variable {name} has no value. It was not set, and has no default value."
                ))
            })?;
            if st.vars.borrow().evaluating.contains(&i) {
                return Err(ExprError::runtime_sde(format!("Variable {name} is part of a circular definition")));
            }
            st.vars.borrow_mut().evaluating.push(i);
            let v = lexical_value(st, id, &default, None);
            st.vars.borrow_mut().evaluating.pop();
            v?
        }
    };
    let mut vars = st.vars.borrow_mut();
    let inst = vars.stacks[i].last_mut().expect("every variable has an instance");
    inst.value = Some(value.clone());
    inst.read = true;
    Ok(value)
}

/// Calculates the default values that are expressions, before any data is processed (spec
/// 7.7.1). This reads the variables that the expressions refer to, so they cannot be set
/// after it.
pub fn evaluate_defaults(st: &mut PState<'_>) -> PResult<()> {
    for (i, def) in st.schema.variables.iter().enumerate() {
        let Some(default @ Prop::Expr(_)) = &def.default else { continue };
        if !def.direction.applies(st.unparsing) || st.vars.borrow().defaults[i].is_some() {
            continue;
        }
        let id = VariableId(i as u32);
        st.vars.borrow_mut().evaluating.push(i);
        let value = lexical_value(st, id, default, None);
        st.vars.borrow_mut().evaluating.pop();
        let value = value.map_err(|e| expr_ctx::expr_err(e, &what(st, id), st.pos).with_loc(&def.loc))?;
        let vars = st.vars.get_mut();
        vars.stacks[i][0].value = Some(value.clone());
        vars.defaults[i] = Some(value);
    }
    Ok(())
}

fn what(st: &PState<'_>, var: VariableId) -> String {
    format!("variable {}", st.schema.variables[var.0 as usize].name)
}

/// Runs the statements that come before the content of a group: pattern asserts,
/// dfdl:newVariableInstance and dfdl:setVariable (spec 9.5).
pub fn before_group(
    st: &mut PState<'_>,
    s: &Statements,
    tc: Option<&TextCtx>,
    current: Option<NodeRef>,
    what_: &str,
) -> PResult<()> {
    pattern_asserts(st, s, tc, what_)?;
    enter_group(st, s, current)
}

/// Creates the variable instances of a group and runs its dfdl:setVariable statements.
pub fn enter_group(st: &mut PState<'_>, s: &Statements, current: Option<NodeRef>) -> PResult<()> {
    for nv in &s.new_variables {
        let applies = st.schema.variables[nv.var.0 as usize].direction.applies(st.unparsing);
        let mut unknown = false;
        let value = match &nv.default {
            // The default of a variable for the other direction is not computed.
            Some(_) if !applies => None,
            // The spec does not allow references to elements that come later (spec 7.7.2),
            // but Daffodil does, and schemas use them to calculate a length only once.
            Some(p) => {
                let value = st.pending_failure(|st| {
                    lexical_value(st, nv.var, p, current).map_err(|e| {
                        let w = format!("dfdl:newVariableInstance of {}", what(st, nv.var));
                        expr_ctx::expr_err(e, &w, st.pos).with_loc(&nv.loc)
                    })
                })?;
                unknown = value.is_err();
                value.ok()
            }
            // Without a default, the instance inherits the default of the variable (spec 7.7.2).
            None => st.vars.borrow().defaults[nv.var.0 as usize].clone(),
        };
        st.vars.borrow_mut().stacks[nv.var.0 as usize].push(VarInstance { value, set: false, read: false, unknown });
    }
    set_variables(st, s, current)
}

/// Removes the variable instances that a group created.
pub fn after_group(st: &mut PState<'_>, s: &Statements) {
    for nv in &s.new_variables {
        st.vars.borrow_mut().stacks[nv.var.0 as usize].pop();
    }
}

pub fn set_variables(st: &mut PState<'_>, s: &Statements, current: Option<NodeRef>) -> PResult<()> {
    for sv in &s.set_variables {
        // A variable for the other direction is not set.
        if !st.schema.variables[sv.var.0 as usize].direction.applies(st.unparsing) {
            continue;
        }
        let w = what(st, sv.var);
        let v = st.pending_failure(|st| {
            lexical_value(st, sv.var, &sv.value, current)
                .map_err(|e| expr_ctx::expr_err(e, &format!("dfdl:setVariable of {w}"), st.pos).with_loc(&sv.loc))
        })?;
        assign(st, sv.var, v.ok())?;
    }
    Ok(())
}

/// Sets the current instance of a variable to `v`, which already has the type of the
/// variable, or is `None` if only a later unparse pass will know the value. A variable
/// instance is set once, and not after it was read.
fn assign(st: &mut PState<'_>, var: VariableId, v: Option<Value>) -> PResult<()> {
    let w = what(st, var);
    let (set, read) = {
        let vars = st.vars.borrow();
        let inst = vars.stacks[var.0 as usize].last().expect("every variable has an instance");
        (inst.set, inst.read)
    };
    if set {
        return Err(st.sde(&w, format!("Cannot set {w} twice. State was: VariableSet.")));
    }
    if read {
        let m = format!("Cannot set {w} after reading the default value. State was: VariableRead.");
        st.report(Check::VariableSetAfterRead, &w, m)?;
    }
    let mut vars = st.vars.borrow_mut();
    let inst = vars.stacks[var.0 as usize].last_mut().expect("every variable has an instance");
    inst.unknown = v.is_none();
    inst.value = v;
    inst.set = true;
    Ok(())
}

/// Sets a variable to a value that the processor computed, such as the result of a layer.
pub fn set_variable_value(st: &mut PState<'_>, var: VariableId, v: &Value) -> PResult<()> {
    let def = &st.schema.variables[var.0 as usize];
    let v = v.cast_to(def.prim).map_err(|m| st.sde(&what(st, var), m))?;
    assign(st, var, Some(v))
}

/// Checks dfdl:assert and dfdl:discriminator with testKind 'pattern' at the current position.
pub fn pattern_asserts(st: &mut PState<'_>, s: &Statements, tc: Option<&TextCtx>, what_: &str) -> PResult<()> {
    for (a, is_disc) in s.asserts.iter().map(|a| (a, false)).chain(s.discriminators.iter().map(|a| (a, true))) {
        let Test::Pattern(p) = &a.test else { continue };
        let Some(tc) = tc else {
            return Err(st.sde(what_, "A pattern assertion requires the encoding property"));
        };
        let ok = pattern_matches(st, tc, p, what_)?.is_some();
        outcome(st, a, is_disc, ok, None, what_)?;
    }
    Ok(())
}

/// Evaluates the expression discriminators of a component whose parse, or one of whose
/// earlier statements, ended in a processing error: a discriminator that is true still
/// resolves a point of uncertainty (spec 9.5). Errors in the discriminators are ignored,
/// and `err` is returned.
pub fn after_error(st: &mut PState<'_>, s: &Statements, current: Option<NodeRef>, what_: &str, err: PErr) -> PErr {
    if matches!(err, PErr::Parse(_)) {
        for a in &s.discriminators {
            if let Test::Expr(e) = &a.test
                && matches!(expr_ctx::eval_bool(st, e, current, what_), Ok(true))
            {
                Pou::discriminate(&mut st.pous);
            }
        }
    }
    err
}

/// Matches a regular expression at the current position; returns the end of the match.
pub fn pattern_matches(st: &PState<'_>, tc: &TextCtx, pattern: &DfdlRegex, what_: &str) -> PResult<Option<u64>> {
    // Most matches are short, so this decodes more text only while the result can depend on it.
    let most = st.schema.tunables.maximum_regex_match_length_in_characters;
    let mut max = if pattern.can_be_decided() { most.min(1 << 8) } else { most };
    loop {
        let (text, ends) = decode_ahead(st, tc, st.pos, max);
        let all_data = ends.len() <= max;
        if all_data || max == most || pattern.is_decided(&text) {
            let len = pattern.match_len(&text).map_err(|m| st.pe_for(what_, m))?;
            let Some(n) = len.map(|n| text[..n].chars().count()) else { return Ok(None) };
            for p in &ends[..n] {
                content_char(st, tc, *p, st.limit).map_err(|m| st.pe_for(what_, m))?;
            }
            return Ok(Some(ends[n]));
        }
        max = most.min(max * 8);
    }
}

/// Decodes up to `max` characters from `pos`. `ends[i]` is the bit position after `i`
/// characters.
pub fn decode_ahead(st: &PState<'_>, tc: &TextCtx, pos: u64, max: usize) -> (String, Vec<u64>) {
    let mut s = String::new();
    let mut ends = vec![pos];
    let mut p = pos;
    while ends.len() <= max {
        let Some((c, n)) = char_at(st, tc, p) else { break };
        s.push(c);
        p += n;
        ends.push(p);
    }
    (s, ends)
}

/// Runs dfdl:setVariable, then expression asserts and discriminators, after an element
/// was parsed. `current` is the element.
pub fn after_element(st: &mut PState<'_>, s: &Statements, current: Option<NodeRef>, what_: &str) -> PResult<()> {
    if let Err(err) = set_variables(st, s, current) {
        return Err(after_error(st, s, current, what_, err));
    }
    expression_asserts(st, s, current, what_)
}

pub fn expression_asserts(st: &mut PState<'_>, s: &Statements, current: Option<NodeRef>, what_: &str) -> PResult<()> {
    for a in &s.asserts {
        if let Test::Expr(e) = &a.test {
            let r = expr_ctx::eval_bool(st, e, current, what_).and_then(|ok| outcome(st, a, false, ok, current, what_));
            if let Err(err) = r {
                return Err(after_error(st, s, current, what_, err));
            }
        }
    }
    for a in &s.discriminators {
        if let Test::Expr(e) = &a.test {
            let ok = expr_ctx::eval_discriminator(st, e, current, what_)?;
            outcome(st, a, true, ok, current, what_)?;
        }
    }
    Ok(())
}

fn outcome(
    st: &mut PState<'_>,
    a: &Assertion,
    is_disc: bool,
    ok: bool,
    current: Option<NodeRef>,
    what_: &str,
) -> PResult<()> {
    if ok {
        if is_disc {
            Pou::discriminate(&mut st.pous);
        }
        return Ok(());
    }
    let msg = match &a.message {
        // The test failed in any case, so a message that cannot be evaluated is reported
        // with the failure.
        Some(p) => match expr_ctx::prop(st, p, current, what_, |v| Ok(v.to_canonical_string())) {
            Ok(m) => m,
            Err(PErr::Parse(d)) => format!("Assertion message expression evaluation failed: {}", d.message),
            Err(e) => return Err(e),
        },
        None => match &a.test {
            Test::Expr(e) => format!("{} failed", e.source.trim()),
            Test::Pattern(p) => format!("pattern '{p}' did not match"),
        },
    };
    let label = if is_disc { "Discriminator failed" } else { "Assertion failed" };
    // The value of a simple element helps to see why its test failed.
    let parsed = match current {
        Some(NodeRef::Real(id)) => st.infoset.node(id).value.as_ref().map(|v| v.to_canonical_string()),
        _ => None,
    };
    let msg = match parsed {
        Some(v) => format!("{msg}. Parsed value was: {v}"),
        None => msg,
    };
    let d = Diagnostic::new(DiagKind::ParseError, format!("{label}: {msg}"))
        .with_component(what_.to_string())
        .with_loc(Some(a.loc.clone()))
        .at_bit(st.pos);
    if !is_disc && a.failure == FailureType::RecoverableError {
        st.warnings.push(Diagnostic { kind: DiagKind::Warning, ..d });
        return Ok(());
    }
    Err(PErr::Parse(d))
}
