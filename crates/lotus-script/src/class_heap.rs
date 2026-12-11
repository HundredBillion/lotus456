//! Trial deletion of cycles reachable through script class fields. Each
//! graph entry owns one temporary reference. After subtracting that and
//! the edges counted here, any remaining reference is an external root.
use crate::interp::{Instance, ObjRef, VarRef};
use crate::value::{Array, List, Record, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub(crate) struct ClassHeap {
    objects: Vec<Weak<RefCell<Instance>>>,
    next_collection: usize,
}

impl ClassHeap {
    pub fn track(&mut self, object: &ObjRef) {
        if self.objects.len() >= self.next_collection.max(64) {
            self.collect();
            self.next_collection = self.objects.len().saturating_mul(2).max(64);
        }
        self.objects.push(Rc::downgrade(object));
    }

    fn collect(&mut self) {
        let mut graph = Graph::default();
        for object in self.objects.iter().filter_map(Weak::upgrade) {
            graph.insert(Node::Object(object));
        }
        graph.release_cycles();
        self.objects.retain(|object| object.strong_count() > 0);
    }
}

impl Drop for ClassHeap {
    fn drop(&mut self) {
        self.collect();
    }
}

enum Node {
    Object(ObjRef),
    Variable(VarRef),
    Array(Rc<RefCell<Array>>),
    List(Rc<RefCell<List>>),
    Record(Rc<RefCell<Record>>),
}

impl Node {
    fn from_value(v: &Value) -> Option<Self> {
        Some(match v {
            Value::Object(x) => Self::Object(x.clone()),
            Value::Array(x) => Self::Array(x.clone()),
            Value::List(x) => Self::List(x.clone()),
            Value::Record(x) => Self::Record(x.clone()),
            _ => return None,
        })
    }

    fn identity(&self) -> (*const (), usize) {
        fn info<T>(x: &Rc<T>) -> (*const (), usize) {
            (Rc::as_ptr(x).cast(), Rc::strong_count(x))
        }
        match self {
            Self::Object(x) => info(x),
            Self::Variable(x) => info(x),
            Self::Array(x) => info(x),
            Self::List(x) => info(x),
            Self::Record(x) => info(x),
        }
    }

    fn children(&self) -> Vec<Node> {
        // A host may have borrowed a node. Omitting its outgoing edges
        // conservatively makes their targets look externally owned.
        match self {
            Self::Object(x) => x
                .try_borrow()
                .map(|x| x.fields.values().cloned().map(Self::Variable).collect()),
            Self::Variable(x) => x
                .try_borrow()
                .map(|x| Self::from_value(&x.value).into_iter().collect()),
            Self::Array(x) => x
                .try_borrow()
                .map(|x| x.data.iter().filter_map(Self::from_value).collect()),
            Self::List(x) => x.try_borrow().map(|x| {
                x.items
                    .iter()
                    .filter_map(|(_, v)| Self::from_value(v))
                    .collect()
            }),
            Self::Record(x) => x.try_borrow().map(|x| {
                x.fields
                    .iter()
                    .filter_map(|(_, v)| Self::from_value(v))
                    .collect()
            }),
        }
        .unwrap_or_default()
    }
}

#[derive(Default)]
struct Graph {
    index: HashMap<*const (), usize>,
    nodes: Vec<Node>,
}

impl Graph {
    fn insert(&mut self, node: Node) -> usize {
        let key = node.identity().0;
        *self.index.entry(key).or_insert_with(|| {
            self.nodes.push(node);
            self.nodes.len() - 1
        })
    }

    fn release_cycles(&mut self) {
        let mut edges = Vec::new();
        while edges.len() < self.nodes.len() {
            let children = self.nodes[edges.len()].children();
            edges.push(
                children
                    .into_iter()
                    .map(|child| self.insert(child))
                    .collect::<Vec<_>>(),
            );
        }
        let mut incoming = vec![0; self.nodes.len()];
        for &child in edges.iter().flatten() {
            incoming[child] += 1;
        }
        let mut pending: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, node)| node.identity().1 > incoming[*i] + 1)
            .map(|(i, _)| i)
            .collect();
        let mut live = vec![false; self.nodes.len()];
        while let Some(i) = pending.pop() {
            if !std::mem::replace(&mut live[i], true) {
                pending.extend_from_slice(&edges[i]);
            }
        }
        // All nodes are still pinned, so breaking edges cannot recursively
        // destroy a long chain before the sweep finishes.
        for (node, live) in self.nodes.iter().zip(live) {
            if !live {
                match node {
                    Node::Object(x) => x.borrow_mut().fields.clear(),
                    Node::Variable(x) => x.borrow_mut().value = Value::Nothing,
                    Node::Array(x) => x.borrow_mut().data.clear(),
                    Node::List(x) => x.borrow_mut().items.clear(),
                    Node::Record(x) => x.borrow_mut().fields.clear(),
                }
            }
        }
    }
}
