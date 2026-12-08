//! stringer.go: the text participle prints for a node in "expected ..." and "sub-expression ..." messages.
use super::build::{Grammar, Mode, Node, NodeId};
use super::quoting::quote;

/// stringer - `stringern(n, 1)`: depth 1, so a sequence is printed by its first element only.
pub(crate) fn stringer(grammar: &Grammar, id: NodeId) -> String {
    let mut visitor = Visitor { grammar, out: String::new() };
    visitor.visit(id);
    visitor.out
}

struct Visitor<'a> {
    grammar: &'a Grammar,
    out: String,
}

impl Visitor<'_> {
    fn visit(&mut self, id: NodeId) {
        match &self.grammar.nodes[id] {
            Node::Disj(nodes) => self.visit_disj(nodes),
            Node::Strct { expr, .. } | Node::Capture { node: expr, .. } => self.visit(*expr),
            Node::Seq(elements) => self.visit(elements[0]),
            Node::Reference { typ } => self.out.push_str(&format!("<{}>", typ.to_lowercase())),
            Node::Literal { text, .. } => self.out.push_str(&quote(text)),
            Node::Group { expr, mode } => self.visit_group(*expr, *mode),
        }
    }

    fn visit_disj(&mut self, nodes: &[NodeId]) {
        for (i, node) in nodes.iter().enumerate() {
            if i > 0 {
                self.out.push_str(" | ");
            }
            self.visit(*node);
        }
    }

    fn visit_group(&mut self, expr: NodeId, mode: Mode) {
        let group = self.grammar;
        let composite = mode != Mode::Once && composite_node(group, expr);
        if composite {
            self.out.push('(');
        }
        match self.inner_once_group(expr) {
            Some(inner) => self.visit(inner),
            None => self.visit(expr),
        }
        if composite {
            self.out.push(')');
        }
        self.out.push_str(match mode {
            Mode::NonEmpty => "!",
            Mode::ZeroOrOne => "?",
            Mode::ZeroOrMore => "*",
            Mode::Once => "",
        });
    }

    // a group(once) child: its content is printed without the wrapper
    fn inner_once_group(&self, expr: NodeId) -> Option<NodeId> {
        match &self.grammar.nodes[expr] {
            Node::Group { expr: expression, mode: Mode::Once } => Some(*expression),
            _ => None,
        }
    }
}

fn composite_node(grammar: &Grammar, id: NodeId) -> bool {
    match &grammar.nodes[id] {
        Node::Seq(elements) => elements.len() > 1,
        Node::Disj(nodes) => nodes.iter().any(|node| composite_node(grammar, *node)),
        Node::Reference { .. } | Node::Literal { .. } => false,
        Node::Strct { expr, .. } | Node::Group { expr, .. } => composite_node(grammar, *expr),
        Node::Capture { node, .. } => composite_node(grammar, *node),
    }
}
