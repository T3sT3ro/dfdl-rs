//! Static checks of the paths in expressions (spec 18 and the list of Schema Definition
//! Errors in appendix B): every step must name an element that the schema can have at
//! that place, a relative path must not go above the root, a predicate can only index an
//! array, a path where one value is expected must not go to an array without an index, and
//! a path whose value is used must not lead to a complex element.

use dfdl_core::props::{OccursCountKind, SequenceKind};
use dfdl_core::{Check, Diagnostic, PrimType, SchemaLoc};
use dfdl_expr::CompiledExpr;
use dfdl_expr::ast::{Axis, BinaryOp, Expr, Func, NodeTest, Path, Step};
use dfdl_ir::{Content, ElementId, Schema, Term};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// An expression and the element that is the current element when it is evaluated.
pub struct ExprUse {
    pub expr: Arc<CompiledExpr>,
    pub context: ElementId,
    pub loc: SchemaLoc,
    pub what: String,
}

/// Checks the paths of all expressions against the element tree of the schema.
pub fn check(schema: &Schema, uses: &[ExprUse], warnings: &mut Vec<Diagnostic>) -> Result<(), Diagnostic> {
    let tree = Tree::new(schema);
    let counts = RefCell::new(BTreeMap::new());
    let sde = |u: &ExprUse, m: String| Diagnostic::sde(m).with_component(u.what.clone()).with_loc(Some(u.loc.clone()));
    for (index, u) in uses.iter().enumerate() {
        let c = Checker { schema, tree: &tree, u, index, counts: &counts, problems: Default::default() };
        let result = c.expr(&u.expr.ast);
        result.map_err(|m| sde(u, m))?;
        for (check, m) in c.problems.take() {
            schema.rules.report(check, sde(u, m), warnings)?;
        }
    }
    // An expression in a shared group has a use for each place of the group. Its fn:count
    // argument must be an array in all of them, or in none, as in Daffodil, and an array or
    // an optional element in at least one.
    for ((.., arg), c) in counts.into_inner() {
        if c.array && (c.optional || c.scalar) {
            let m = format!(
                "The argument '{arg}' of fn:count is ambiguous: the expression is in a group that is used in \
                 several places, and the argument is an array in some of them, but not in all"
            );
            return Err(sde(&uses[c.index], m));
        }
        if !c.array && !c.optional {
            let m = format!("The argument of fn:count must be a path to an array or optional element, not '{arg}'");
            return Err(sde(&uses[c.index], m));
        }
    }
    Ok(())
}

/// A call of fn:count: where its expression is in the schema, and its argument.
type CountKey = (String, u32, u32, String);

/// What the argument of a call of fn:count is in the places of the expression.
#[derive(Default)]
struct CountArg {
    /// An array in some place.
    array: bool,
    /// An optional element in some place.
    optional: bool,
    /// Something else in some place.
    scalar: bool,
    /// The first use of the expression.
    index: usize,
}

/// Checks that every path of a dfdl:occursCount expression starts at the root or with an
/// upward step. Other relative paths start at the element whose occurrences are counted,
/// which is not parsed yet (spec 16).
pub fn check_no_forward_paths(e: &Expr) -> Result<(), String> {
    match e {
        Expr::Literal(_) | Expr::Variable(_) => Ok(()),
        Expr::Path(p) => match p.steps.first() {
            Some(s) if !p.absolute && s.axis != Axis::Parent => {
                Err(format!("Path expression must be absolute or begin with an upward step: '{p}'"))
            }
            _ => Ok(()),
        },
        Expr::Filter { base, .. } => check_no_forward_paths(base),
        Expr::FunctionCall(f) => f.args.iter().try_for_each(check_no_forward_paths),
        Expr::Unary { operand, .. } => check_no_forward_paths(operand),
        Expr::Binary { left, right, .. } => {
            check_no_forward_paths(left)?;
            check_no_forward_paths(right)
        }
        Expr::If { condition, then_branch, else_branch } => {
            check_no_forward_paths(condition)?;
            check_no_forward_paths(then_branch)?;
            check_no_forward_paths(else_branch)
        }
    }
}

/// Parents and children of the element declarations, starting from the roots.
struct Tree {
    roots: Vec<ElementId>,
    parent: HashMap<ElementId, ElementId>,
    children: HashMap<ElementId, Vec<ElementId>>,
    /// The choice branches that contain an element, from the root down: the address of each
    /// choice and the index of the branch.
    branches: HashMap<ElementId, Vec<(usize, usize)>>,
    /// The element that contains a choice, by the address of the choice.
    choice_owner: HashMap<usize, ElementId>,
    /// The addresses of the unordered sequences among the choices.
    unordered: HashSet<usize>,
}

impl Tree {
    fn new(schema: &Schema) -> Tree {
        let mut t = Tree {
            roots: schema.roots.clone(),
            parent: HashMap::new(),
            children: HashMap::new(),
            branches: HashMap::new(),
            choice_owner: HashMap::new(),
            unordered: HashSet::new(),
        };
        let mut todo = schema.roots.clone();
        while let Some(id) = todo.pop() {
            let mut kids = Vec::new();
            if let Content::Complex(term) = &schema.element(id).content {
                collect_unordered(term, &mut t.unordered);
                let outer = t.branches.get(&id).cloned().unwrap_or_default();
                collect(term, &mut outer.clone(), &mut |k, path| {
                    kids.push(k);
                    t.choice_owner.extend(path[outer.len()..].iter().map(|(choice, _)| (*choice, id)));
                    t.branches.insert(k, path.to_vec());
                });
            }
            for k in &kids {
                t.parent.insert(*k, id);
            }
            todo.extend(kids.iter().copied());
            t.children.insert(id, kids);
        }
        t
    }
}

/// The element declarations of a term, without going into elements, with the choice branches
/// that contain each of them.
fn collect(t: &Term, path: &mut Vec<(usize, usize)>, out: &mut impl FnMut(ElementId, &[(usize, usize)])) {
    match t {
        Term::Element(id) => out(*id, path),
        // An unordered sequence is a repeating choice of its members (spec 14.3.2).
        Term::Sequence(s) if s.kind == SequenceKind::Unordered => {
            collect_branches(&**s as *const _ as usize, &s.children, path, out)
        }
        Term::Sequence(s) => s.children.iter().for_each(|c| collect(c, path, out)),
        Term::Choice(c) => collect_branches(&**c as *const _ as usize, &c.branches, path, out),
    }
}

/// The addresses of the unordered sequences in a term, without going into elements.
fn collect_unordered(t: &Term, out: &mut HashSet<usize>) {
    match t {
        Term::Element(_) => {}
        Term::Sequence(s) => {
            if s.kind == SequenceKind::Unordered {
                out.insert(&**s as *const _ as usize);
            }
            s.children.iter().for_each(|c| collect_unordered(c, out));
        }
        Term::Choice(c) => c.branches.iter().for_each(|b| collect_unordered(b, out)),
    }
}

/// `key` is the address of the choice or the unordered sequence.
fn collect_branches(
    key: usize,
    branches: &[Term],
    path: &mut Vec<(usize, usize)>,
    out: &mut impl FnMut(ElementId, &[(usize, usize)]),
) {
    for (i, b) in branches.iter().enumerate() {
        path.push((key, i));
        collect(b, path, out);
        path.pop();
    }
}

/// How the result of an expression is used.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    /// At most one item, such as the result of a whole expression.
    One,
    /// At most one atomic value, such as an operand of an arithmetic operator.
    Value,
    /// Any sequence, such as the argument of fn:count or an effective boolean value.
    Nodes,
}

/// True for a path to the current element or one of its ancestors, such as `..`.
fn only_goes_up(e: &Expr) -> bool {
    let Expr::Path(p) = e else { return false };
    !p.absolute
        && p.steps.iter().all(|s| {
            matches!(s.axis, Axis::SelfAxis | Axis::Parent) && s.test == NodeTest::AnyNode && s.predicate.is_none()
        })
}

struct Checker<'a> {
    schema: &'a Schema,
    tree: &'a Tree,
    u: &'a ExprUse,
    /// The index of the use in the list of uses.
    index: usize,
    /// For each call of fn:count: whether its argument is an array or an optional element
    /// in some use, and the first use.
    counts: &'a RefCell<BTreeMap<CountKey, CountArg>>,
    /// The problems that checks with a level found.
    problems: RefCell<Vec<(Check, String)>>,
}

impl Checker<'_> {
    /// Checks an expression whose paths must each return at most one element.
    fn expr(&self, e: &Expr) -> Result<(), String> {
        self.expr_in(e, Want::One)
    }

    /// Checks an expression whose result is used as `want` says.
    fn expr_in(&self, e: &Expr, want: Want) -> Result<(), String> {
        match e {
            Expr::Literal(_) | Expr::Variable(_) => Ok(()),
            Expr::Path(p) => {
                let (ids, array) = self.walk(p)?;
                self.check_branches(p, &ids)?;
                match array {
                    // Spec 18.3: one value is expected, not a sequence of several.
                    Some(step) if want != Want::Nodes => {
                        return Err(format!(
                            "Query-style paths are not supported where one value is expected: the path '{p}' can \
                             return more than one element, because {step} is an array and has no index"
                        ));
                    }
                    _ => {}
                }
                let complex = |id: &ElementId| matches!(self.schema.element(*id).content, Content::Complex(_));
                if want == Want::Value && !ids.is_empty() && ids.iter().all(complex) {
                    let name = p.steps.last().map(|s| s.message_name()).unwrap_or_else(|| p.to_string());
                    return Err(format!(
                        "The path '{p}' leads to the complex element {name}, which has no value and cannot be \
                         converted to an atomic value (in the expression '{}')",
                        self.u.expr.source.trim()
                    ));
                }
                Ok(())
            }
            Expr::Filter { base, predicate } => {
                self.expr_in(base, want)?;
                self.expr_in(predicate, Want::Value)
            }
            Expr::FunctionCall(f) => {
                let want = match f.func {
                    // These functions take a sequence, or its effective boolean value.
                    Func::Count | Func::Exists | Func::Empty | Func::ExactlyOne | Func::Not | Func::Boolean => {
                        Want::Nodes
                    }
                    // These functions take an element, which can be complex.
                    Func::LocalName
                    | Func::Name
                    | Func::NamespaceUri
                    | Func::Nilled
                    | Func::ValueLength
                    | Func::ContentLength
                    | Func::CheckConstraints
                    | Func::CheckRangeInclusive
                    | Func::CheckRangeExclusive
                    | Func::String
                    | Func::Data
                    | Func::Trace
                    | Func::Error => Want::One,
                    _ => Want::Value,
                };
                f.args.iter().try_for_each(|a| self.expr_in(a, want))?;
                if matches!(f.func, Func::Count | Func::Exists | Func::Empty | Func::ExactlyOne)
                    && only_goes_up(&f.args[0])
                {
                    let m = format!(
                        "The function {} cannot be applied to the current element or one of its ancestors ('{}')",
                        f.lexical, f.args[0]
                    );
                    self.problems.borrow_mut().push((Check::CountOfAncestor, m));
                } else if f.func == Func::Count {
                    self.count_argument(&f.args[0])?;
                }
                if matches!(f.func, Func::Abs | Func::Ceiling | Func::Floor | Func::Round | Func::RoundHalfToEven) {
                    self.numeric_argument(&f.lexical, &f.args[0])?;
                }
                Ok(())
            }
            Expr::Unary { operand, .. } => self.expr_in(operand, Want::Value),
            Expr::Binary { op, left, right } => {
                // The operands of 'and' and 'or' are effective boolean values.
                let want = if matches!(op, BinaryOp::And | BinaryOp::Or) { Want::Nodes } else { Want::Value };
                self.expr_in(left, want)?;
                self.expr_in(right, want)
            }
            Expr::If { condition, then_branch, else_branch } => {
                self.expr_in(condition, Want::Nodes)?;
                self.expr_in(then_branch, want)?;
                self.expr_in(else_branch, want)
            }
        }
    }

    /// Spec 15: a path in a branch of a choice cannot refer to another branch of the choice.
    /// The members of an unordered sequence are such branches (spec 14.3.2).
    fn check_branches(&self, p: &Path, ids: &[ElementId]) -> Result<(), String> {
        let Some(from) = self.tree.branches.get(&self.u.context) else { return Ok(()) };
        for id in ids {
            let Some(to) = self.tree.branches.get(id) else { continue };
            let shared = from.iter().find(|(choice, b)| {
                to.iter().any(|(c, b2)| c == choice && b2 != b) && self.same_occurrence(p, *choice)
            });
            let Some((choice, _)) = shared else { continue };
            let name = self.schema.element(*id).name.expanded();
            if self.tree.unordered.contains(choice) {
                return Err(format!(
                    "The path '{p}' leads from a member of an unordered sequence to the element {name}, which is \
                     another member of the same sequence (these members are the branches of a choice)"
                ));
            }
            let m = format!(
                "The path '{p}' leads from a branch of a choice to the element {name}, which is in another branch \
                 of the same choice"
            );
            self.problems.borrow_mut().push((Check::PathToOtherBranch, m));
            break;
        }
        Ok(())
    }

    /// True if the path cannot lead to another occurrence of the choice. It can if it goes up
    /// out of an array that contains the choice, and down again: `../../a[1]/b`.
    fn same_occurrence(&self, p: &Path, choice: usize) -> bool {
        // The highest element on the path; `None` is the document node.
        let mut top = (!p.absolute).then_some(self.u.context);
        let (mut level, mut lowest) = (0, 0);
        for s in &p.steps {
            match s.axis {
                Axis::Child => level += 1,
                Axis::Parent => level -= 1,
                Axis::SelfAxis => {}
            }
            if level < lowest {
                lowest = level;
                top = top.and_then(|e| self.tree.parent.get(&e).copied());
            }
        }
        let mut e = self.tree.choice_owner.get(&choice).copied();
        while let Some(id) = e.filter(|_| e != top) {
            if self.schema.element(id).is_array() {
                return false;
            }
            e = self.tree.parent.get(&id).copied();
        }
        true
    }

    /// True if at most one of the elements can be in the infoset, because they are in
    /// different branches of a choice.
    fn exclusive(&self, ids: &[ElementId]) -> bool {
        let branches = |id| self.tree.branches.get(id).map(Vec::as_slice).unwrap_or_default();
        ids.iter().enumerate().all(|(i, a)| {
            ids[i + 1..]
                .iter()
                .all(|b| branches(a).iter().any(|(choice, x)| branches(b).iter().any(|(c, y)| c == choice && x != y)))
        })
    }

    /// Checks that a path given to a numeric function leads to numeric elements. The type
    /// of a path is only known here, after the expression was compiled.
    fn numeric_argument(&self, func: &str, arg: &Expr) -> Result<(), String> {
        let Expr::Path(p) = arg else { return Ok(()) };
        let types: Vec<PrimType> =
            self.path(p)?.iter().filter_map(|id| self.schema.element(*id).simple().map(|s| s.prim)).collect();
        match types.first() {
            Some(t) if types.iter().all(|t| !t.is_numeric()) => {
                Err(format!("The function {func} requires a numeric argument, but the argument '{arg}' has type {t}"))
            }
            _ => Ok(()),
        }
    }

    /// Records whether the argument of fn:count is a path to an array or an optional
    /// element (appendix B).
    fn count_argument(&self, arg: &Expr) -> Result<(), String> {
        let loc = &self.u.loc;
        let key = (loc.doc.to_string(), loc.line, loc.column, arg.to_string());
        let mut counts = self.counts.borrow_mut();
        let c = counts.entry(key).or_insert(CountArg { index: self.index, ..Default::default() });
        match arg {
            Expr::Path(p) if p.steps.last().is_some_and(|s| s.predicate.is_none()) => {
                for id in self.path(p)? {
                    let e = self.schema.element(id);
                    match (e.is_array(), e.is_array_or_optional()) {
                        (true, _) => c.array = true,
                        (false, true) => c.optional = true,
                        (false, false) => c.scalar = true,
                    }
                }
            }
            _ => c.scalar = true,
        }
        Ok(())
    }

    /// The element declarations that a path can reach.
    fn path(&self, p: &Path) -> Result<Vec<ElementId>, String> {
        self.walk(p).map(|(ids, _)| ids)
    }

    /// The element declarations that a path can reach, and the first step that goes down to
    /// an array without an index, if any.
    fn walk(&self, p: &Path) -> Result<(Vec<ElementId>, Option<String>), String> {
        // `None` is the document node.
        let mut current: Vec<Option<ElementId>> = if p.absolute { vec![None] } else { vec![Some(self.u.context)] };
        let mut array = None;
        for step in &p.steps {
            let mut next: Vec<ElementId> = Vec::new();
            for c in &current {
                for n in self.axis(*c, step, p)? {
                    if !next.contains(&n) {
                        next.push(n);
                    }
                }
            }
            if next.is_empty() {
                let name = step.message_name();
                return Err(format!(
                    "Expression Evaluation Error: No element corresponding to step {name} found: child element \
                     {name} does not exist (in the path '{p}')"
                ));
            }
            let required: Vec<ElementId> =
                next.iter().copied().filter(|id| !self.schema.element(*id).is_array_or_optional()).collect();
            if required.len() > 1 && !self.exclusive(&required) {
                let m = format!(
                    "The step {} of the path '{p}' is ambiguous: {} elements match it",
                    step.message_name(),
                    required.len()
                );
                self.problems.borrow_mut().push((Check::AmbiguousPathStep, m));
            }
            if let Some(pred) = &step.predicate {
                self.expr(pred)?;
                // The self and parent axes select one node, so they never index an array.
                if step.axis != Axis::Child {
                    return Err(format!(
                        "Indexing is only allowed on arrays. {step} selects one element, not an array (in the path \
                         '{p}')"
                    ));
                }
                // An optional element is an array if the parser ignores xs:maxOccurs (spec 16.1).
                let repeats = |id: &ElementId| {
                    let o = &self.schema.element(*id).occurs;
                    o.max != Some(1)
                        || (o.min == 0 && !matches!(o.kind, OccursCountKind::Fixed | OccursCountKind::Implicit))
                };
                if !next.iter().any(repeats) {
                    return Err(format!(
                        "Indexing is only allowed on arrays. {step} is not an array (in the path '{p}')"
                    ));
                }
            }
            let is_array = |id: &ElementId| self.schema.element(*id).occurs.max != Some(1);
            if array.is_none() && step.axis == Axis::Child && step.predicate.is_none() && next.iter().any(is_array) {
                array = Some(step.message_name());
            }
            current = next.into_iter().map(Some).collect();
        }
        Ok((current.into_iter().flatten().collect(), array))
    }

    fn axis(&self, from: Option<ElementId>, step: &Step, p: &Path) -> Result<Vec<ElementId>, String> {
        let matches = |id: &ElementId| match &step.test {
            NodeTest::AnyNode => true,
            NodeTest::Name(t) => t.matches(&self.schema.element(*id).name),
        };
        Ok(match (from, step.axis) {
            (None, Axis::Child) => self.tree.roots.iter().copied().filter(matches).collect(),
            (None, _) => Vec::new(),
            (Some(e), Axis::Child) => {
                self.tree.children.get(&e).into_iter().flatten().copied().filter(matches).collect()
            }
            (Some(e), Axis::SelfAxis) => Some(e).into_iter().filter(matches).collect(),
            (Some(e), Axis::Parent) => match self.tree.parent.get(&e) {
                Some(parent) => Some(*parent).into_iter().filter(matches).collect(),
                None => {
                    return Err(format!(
                        "Relative path '{p}' past root element in the expression '{}'",
                        self.u.expr.source.trim()
                    ));
                }
            },
        })
    }
}
