//! stringer.go: the text participle prints for a node in "expected ..." and "sub-expression ..." messages.
use super::build::{Grammar, Mode, Node, NodeId};
use super::goquote::quote;
use std::collections::HashSet;

/// stringer - `stringern(n, 1)`: depth 1, a fresh `seen` set (a node met twice prints as "...").
pub fn stringer(grammar: &Grammar, id: NodeId) -> String {
    let mut visitor = Visitor { grammar: grammar, seen: HashSet::new(), out: String::new() };
    visitor.visit(id, 1);
    visitor.out
}

struct Visitor<'a> {
    grammar: &'a Grammar,
    seen: HashSet<NodeId>,
    out: String,
}

impl<'a> Visitor<'a> {
    fn visit(&mut self, id: NodeId, depth: i32) {
        if self.seen.contains(&id) || depth <= 0 {
            self.out.push_str("...");
            return;
        }
        self.seen.insert(id);
        let group = self.grammar;
        match &group.nodes[id] {
            Node::Disj(nodes) => self.visit_disj(nodes, depth),
            Node::Strct { expr, .. } => self.visit(*expr, depth),
            Node::Seq { .. } => self.visit_seq(id, depth),
            Node::Capture { node, field } => match node {
                Some(n) => self.visit(*n, depth),
                None => self.out.push_str(&format!("<{}>", field.name.to_lowercase())),
            },
            Node::Reference { typ } => self.out.push_str(&format!("<{}>", typ.to_lowercase())),
            Node::Literal { text, .. } => self.out.push_str(&quote(text)),
            Node::Group { expr, mode } => self.visit_group(*expr, *mode, depth),
        }
    }

    fn visit_disj(&mut self, nodes: &[NodeId], depth: i32) {
        for (i, node) in nodes.iter().enumerate() {
            if i > 0 {
                self.out.push_str(" | ");
            }
            self.visit(*node, depth);
        }
    }

    fn visit_seq(&mut self, id: NodeId, depth: i32) {
        let group = self.grammar;
        let mut current = Some(id);
        let mut i = 0;
        while let Some(node) = current {
            if depth - i <= 0 {
                break;
            }
            if node != id {
                self.out.push(' ');
            }
            if let Node::Seq { node, next } = &group.nodes[node] {
                self.visit(*node, depth - i);
                current = *next;
            }
            i += 1;
        }
    }

    fn visit_group(&mut self, expr: NodeId, mode: Mode, depth: i32) {
        let group = self.grammar;
        let composite = mode != Mode::Once && composite_node(group, &mut HashSet::new(), Some(expr));
        if composite {
            self.out.push('(');
        }
        match self.inner_once_group(expr) {
            Some(inner) => self.visit(inner, depth),
            None => self.visit(expr, depth),
        }
        if composite {
            self.out.push(')');
        }
        self.out.push_str(match mode {
            Mode::NonEmpty => "!",
            Mode::ZeroOrOne => "?",
            Mode::ZeroOrMore => "*",
            Mode::OneOrMore => "+",
            Mode::Once => "",
        });
    }

    // a group(once) child, or a capture of a group(once): its content is printed without the wrapper
    fn inner_once_group(&self, expr: NodeId) -> Option<NodeId> {
        let group = self.grammar;
        match &group.nodes[expr] {
            Node::Group { expr: expression, mode: Mode::Once } => Some(*expression),
            Node::Capture { node: Some(n), .. } => match &group.nodes[*n] {
                Node::Group { expr: expression, mode: Mode::Once } => Some(*expression),
                _ => None,
            },
            _ => None,
        }
    }
}

fn composite_node(grammar: &Grammar, seen: &mut HashSet<NodeId>, n: Option<NodeId>) -> bool {
    let id = match n {
        Some(id) if !seen.contains(&id) => id,
        _ => return false,
    };
    seen.insert(id);
    match &grammar.nodes[id] {
        Node::Seq { next, .. } => next.is_some(),
        Node::Disj(nodes) => nodes.iter().any(|node| composite_node(grammar, seen, Some(*node))),
        Node::Reference { .. } | Node::Literal { .. } => false,
        Node::Strct { expr, .. } => composite_node(grammar, seen, Some(*expr)),
        Node::Capture { node, .. } => composite_node(grammar, seen, *node),
        Node::Group { expr, .. } => composite_node(grammar, seen, Some(*expr)),
    }
}
