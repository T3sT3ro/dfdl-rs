//! Static checks of the paths in expressions (spec 18 and the list of Schema Definition
//! Errors in appendix B): every step must name an element that the schema can have at
//! that place, a relative path must not go above the root, and a predicate can only
//! index an array.

use dfdl_core::props::OccursCountKind;
use dfdl_core::{Diagnostic, SchemaLoc};
use dfdl_expr::CompiledExpr;
use dfdl_expr::ast::{Axis, Expr, Func, NodeTest, Path, Step};
use dfdl_ir::{Content, ElementId, Schema, Term};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// An expression and the element that is the current element when it is evaluated.
pub struct ExprUse {
    pub expr: Arc<CompiledExpr>,
    pub context: ElementId,
    pub loc: SchemaLoc,
    pub what: String,
}

/// Checks the paths of all expressions against the element tree of the schema.
pub fn check(schema: &Schema, uses: &[ExprUse]) -> Result<(), Diagnostic> {
    let tree = Tree::new(schema);
    let counts = RefCell::new(BTreeMap::new());
    let sde = |u: &ExprUse, m: String| Diagnostic::sde(m).with_component(u.what.clone()).with_loc(Some(u.loc.clone()));
    for (index, u) in uses.iter().enumerate() {
        let c = Checker { schema, tree: &tree, u, index, counts: &counts };
        c.expr(&u.expr.ast).map_err(|m| sde(u, m))?;
    }
    // An expression in a shared group has a use for each place of the group. Its fn:count
    // argument must be an array or an optional element in at least one of them.
    for ((.., arg), (repeats, index)) in counts.into_inner() {
        if !repeats {
            let m = format!("The argument of fn:count must be a path to an array or optional element, not '{arg}'");
            return Err(sde(&uses[index], m));
        }
    }
    Ok(())
}

/// A call of fn:count: where its expression is in the schema, and its argument.
type CountKey = (String, u32, u32, String);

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
}

impl Tree {
    fn new(schema: &Schema) -> Tree {
        let mut t = Tree { roots: schema.roots.clone(), parent: HashMap::new(), children: HashMap::new() };
        let mut todo = schema.roots.clone();
        while let Some(id) = todo.pop() {
            let mut kids = Vec::new();
            if let Content::Complex(term) = &schema.element(id).content {
                collect(term, &mut kids);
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

/// The element declarations of a term, without going into elements.
fn collect(t: &Term, out: &mut Vec<ElementId>) {
    match t {
        Term::Element(id) => out.push(*id),
        Term::Sequence(s) => s.children.iter().for_each(|c| collect(c, out)),
        Term::Choice(c) => c.branches.iter().for_each(|b| collect(b, out)),
    }
}

struct Checker<'a> {
    schema: &'a Schema,
    tree: &'a Tree,
    u: &'a ExprUse,
    /// The index of the use in the list of uses.
    index: usize,
    /// For each call of fn:count: whether its argument is an array or an optional element
    /// in some use, and the first use.
    counts: &'a RefCell<BTreeMap<CountKey, (bool, usize)>>,
}

impl Checker<'_> {
    fn expr(&self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::Literal(_) | Expr::Variable(_) => Ok(()),
            Expr::Path(p) => self.path(p).map(drop),
            Expr::Filter { base, predicate } => {
                self.expr(base)?;
                self.expr(predicate)
            }
            Expr::FunctionCall(f) => {
                f.args.iter().try_for_each(|a| self.expr(a))?;
                if f.func == Func::Count {
                    self.count_argument(&f.args[0])?;
                }
                Ok(())
            }
            Expr::Unary { operand, .. } => self.expr(operand),
            Expr::Binary { left, right, .. } => {
                self.expr(left)?;
                self.expr(right)
            }
            Expr::If { condition, then_branch, else_branch } => {
                self.expr(condition)?;
                self.expr(then_branch)?;
                self.expr(else_branch)
            }
        }
    }

    /// Records whether the argument of fn:count is a path to an array or an optional
    /// element (appendix B).
    fn count_argument(&self, arg: &Expr) -> Result<(), String> {
        let repeats = match arg {
            Expr::Path(p) if p.steps.last().is_some_and(|s| s.predicate.is_none()) => {
                self.path(p)?.iter().any(|id| self.schema.element(*id).is_array_or_optional())
            }
            _ => false,
        };
        let loc = &self.u.loc;
        let key = (loc.doc.to_string(), loc.line, loc.column, arg.to_string());
        self.counts.borrow_mut().entry(key).or_insert((false, self.index)).0 |= repeats;
        Ok(())
    }

    /// The element declarations that a path can reach. `None` is the document node.
    fn path(&self, p: &Path) -> Result<Vec<ElementId>, String> {
        let mut current: Vec<Option<ElementId>> = if p.absolute { vec![None] } else { vec![Some(self.u.context)] };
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
            if let Some(pred) = &step.predicate {
                self.expr(pred)?;
                // The self and parent axes select one node, so they never index an array.
                if step.axis != Axis::Child {
                    return Err(format!(
                        "Indexing is only allowed on arrays. {step} selects one element, not an array (in the path \
                         '{p}')"
                    ));
                }
                // Like Daffodil, treat an optional element with occursCountKind 'parsed' or
                // 'stopValue' as an array.
                let repeats = |id: &ElementId| {
                    let o = &self.schema.element(*id).occurs;
                    o.max != Some(1)
                        || (o.min == 0 && matches!(o.kind, OccursCountKind::Parsed | OccursCountKind::StopValue))
                };
                if !next.iter().any(repeats) {
                    return Err(format!(
                        "Indexing is only allowed on arrays. {step} is not an array (in the path '{p}')"
                    ));
                }
            }
            current = next.into_iter().map(Some).collect();
        }
        Ok(current.into_iter().flatten().collect())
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
