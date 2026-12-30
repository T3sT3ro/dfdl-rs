//! The DFDL information set (spec 4): a tree of element items with typed values.
//!
//! Nodes live in an arena and are only appended, so a parser can undo everything that
//! happened after a point of uncertainty by truncating ([`Infoset::mark`] and
//! [`Infoset::reset`]).

use crate::{PrimType, QName, Value};

/// Index of a node in the arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

/// An element information item.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: QName,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// The value of a simple element; `None` for complex and nilled elements, and for
    /// simple elements whose value is not known yet.
    pub value: Option<Value>,
    /// The declared type of a simple element; `None` for complex elements.
    pub prim: Option<PrimType>,
    pub nilled: bool,
    /// Elements of hidden groups are kept for expressions but not output.
    pub hidden: bool,
    /// The index of the element declaration in the schema IR.
    pub decl: u32,
    /// The bit range of the element's representation in the data, from the start of
    /// its initiator to the end of its terminator.
    pub data_range: Option<(u64, u64)>,
    /// The bit range of the element's content (without markup).
    pub content_range: Option<(u64, u64)>,
    /// The bit range of the element's value: the content without padding and fill, or
    /// for a complex element without its unused bits at the end (dfdl:valueLength).
    pub value_range: Option<(u64, u64)>,
}

/// An element of an infoset to unparse, as an infoset reader (for example of XML) gives it.
/// Values are still text; the unparser converts them to the types of the schema.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputElement {
    pub name: QName,
    /// The value of the element's `xsi:nil` attribute, if it has one.
    pub nil: Option<String>,
    /// The text of a simple element.
    pub text: String,
    pub children: Vec<InputElement>,
    /// The string that the element holds as XML, if its only child is a `stringAsXml`
    /// element. It is the value of a string with Daffodil's
    /// `dfdlx:runtimeProperties="stringAsXml=true"`.
    pub xml: Option<String>,
}

/// A saved state of an [`Infoset`], see [`Infoset::mark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfosetMark {
    len: u32,
    parent: Option<(NodeId, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Infoset {
    nodes: Vec<Node>,
    root: Option<NodeId>,
}

impl Infoset {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0 as usize]
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Adds an element. Without a parent it becomes the root.
    pub fn add(&mut self, parent: Option<NodeId>, name: QName, prim: Option<PrimType>, decl: u32) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            name,
            parent,
            children: Vec::new(),
            value: None,
            prim,
            nilled: false,
            hidden: false,
            decl,
            data_range: None,
            content_range: None,
            value_range: None,
        });
        match parent {
            Some(p) => self.nodes[p.0 as usize].children.push(id),
            None => self.root = Some(id),
        }
        id
    }

    /// Saves the state before adding more children to `parent`.
    pub fn mark(&self, parent: Option<NodeId>) -> InfosetMark {
        InfosetMark { len: self.nodes.len() as u32, parent: parent.map(|p| (p, self.node(p).children.len() as u32)) }
    }

    /// The nodes that were added after `mark`.
    pub fn since(&self, mark: InfosetMark) -> &[Node] {
        &self.nodes[mark.len as usize..]
    }

    /// The first node that was added after `mark`.
    pub fn first_since(&self, mark: InfosetMark) -> Option<NodeId> {
        ((mark.len as usize) < self.nodes.len()).then_some(NodeId(mark.len))
    }

    /// Removes every node that was added after `mark`.
    pub fn reset(&mut self, mark: InfosetMark) {
        self.nodes.truncate(mark.len as usize);
        if let Some((p, n)) = mark.parent {
            self.nodes[p.0 as usize].children.truncate(n as usize);
        }
        if self.root.is_some_and(|r| r.0 >= mark.len) {
            self.root = None;
        }
    }

    /// Removes one node, which must be the last child of its parent and the last node.
    pub fn remove_last(&mut self, id: NodeId) {
        assert_eq!(id.0 as usize + 1, self.nodes.len(), "only the last node can be removed");
        let parent = self.nodes[id.0 as usize].parent;
        self.nodes.pop();
        match parent {
            Some(p) => {
                let c = &mut self.nodes[p.0 as usize].children;
                assert_eq!(c.pop(), Some(id));
            }
            None => self.root = None,
        }
    }

    /// The child elements of `id` that have the given name.
    /// The visible part of the tree under `id` as input for the unparser, as an infoset
    /// writer and reader would pass it on.
    pub fn to_input(&self, id: NodeId) -> InputElement {
        let n = self.node(id);
        InputElement {
            name: n.name.clone(),
            nil: n.nilled.then(|| "true".to_string()),
            text: n.value.as_ref().map(Value::to_canonical_string).unwrap_or_default(),
            children: n.children.iter().filter(|c| !self.node(**c).hidden).map(|c| self.to_input(*c)).collect(),
            xml: None,
        }
    }

    pub fn children_named<'a>(&'a self, id: NodeId, name: &'a QName) -> impl Iterator<Item = NodeId> + 'a {
        self.node(id).children.iter().copied().filter(move |c| &self.node(*c).name == name)
    }
}
