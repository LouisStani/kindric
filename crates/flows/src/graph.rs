//! A blueprint's graph as a run walks it: a walk from Start splits the edges into those that go
//! forward and those that go back to a node still on the walk's path, which close loops.

use std::collections::HashSet;

use crate::blueprint::{Blueprint, Branch};

/// The graph split into edges that go forward and edges that go back to an earlier node, found
/// by a walk from Start: an edge to a node still on the walk's path closes a loop.
pub(crate) struct Graph<'a> {
    pub(crate) start: &'a str,
    pub(crate) forward: Vec<(&'a str, &'a str, Option<Branch>)>,
    pub(crate) back: Vec<(&'a str, &'a str)>,
    /// Indices in the blueprint's edges of the edges that go back.
    pub(crate) back_edges: HashSet<usize>,
    /// Nodes in an order where each comes after every node with a forward edge to it.
    pub(crate) order: Vec<&'a str>,
}

impl<'a> Graph<'a> {
    pub(crate) fn new(blueprint: &'a Blueprint) -> Self {
        let start = blueprint.start().map_or("", |node| node.id.as_str());
        let mut forward = Vec::new();
        let mut back = Vec::new();
        let mut back_edges = HashSet::new();
        let mut on_path = HashSet::new();
        let mut done = HashSet::new();
        let mut finished = Vec::new();
        // Iterative depth-first walk: (node, index of the next edge to follow).
        let mut stack: Vec<(&str, usize)> = vec![(start, 0)];
        on_path.insert(start);
        while let Some((node, next)) = stack.last_mut() {
            let node: &str = node;
            let edge = blueprint
                .edges
                .iter()
                .enumerate()
                .filter(|(_, edge)| edge.from == node)
                .nth(*next);
            *next += 1;
            match edge {
                Some((index, edge)) => {
                    let to = edge.to.as_str();
                    if on_path.contains(to) {
                        back.push((node, to));
                        back_edges.insert(index);
                    } else {
                        forward.push((node, to, edge.branch));
                        if !done.contains(to) {
                            on_path.insert(to);
                            stack.push((to, 0));
                        }
                    }
                }
                None => {
                    on_path.remove(node);
                    done.insert(node);
                    finished.push(node);
                    stack.pop();
                }
            }
        }
        finished.reverse();
        Self {
            start,
            forward,
            back,
            back_edges,
            order: finished,
        }
    }

    pub(crate) fn reached(&self) -> HashSet<&'a str> {
        self.order.iter().copied().collect()
    }
}

/// `from` and every node a forward path leads to from it.
pub(crate) fn forward_reach<'a>(graph: &Graph<'a>, from: &'a str) -> HashSet<&'a str> {
    let mut seen = HashSet::from([from]);
    let mut queue = vec![from];
    while let Some(node) = queue.pop() {
        for &(a, b, _) in &graph.forward {
            if a == node && seen.insert(b) {
                queue.push(b);
            }
        }
    }
    seen
}

/// `to` and every node with a forward path to it.
pub(crate) fn backward_reach<'a>(graph: &Graph<'a>, to: &'a str) -> HashSet<&'a str> {
    let mut seen = HashSet::from([to]);
    let mut queue = vec![to];
    while let Some(node) = queue.pop() {
        for &(a, b, _) in &graph.forward {
            if b == node && seen.insert(a) {
                queue.push(a);
            }
        }
    }
    seen
}
