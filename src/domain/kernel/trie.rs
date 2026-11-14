//! silo-pkg shim `trie` (owner: G5) -- github.com/pgsty/silo-pkg/v3/trie
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::BTreeMap;

/// Node trie tree node container carries value and children.
#[derive(Debug, Clone, Default)]
pub struct Node {
    exists: bool,
    value: String,
    child: BTreeMap<char, Node>,
}

impl Node {
    /// newNode create a new trie node.
    pub fn newNode() -> Node {
        Node { exists: false, value: String::new(), child: BTreeMap::new() }
    }
}

/// Trie is a trie container.
#[derive(Debug, Clone, Default)]
pub struct Trie {
    root: Node,
    size: usize,
}

/// NewTrie create a new trie.
pub fn NewTrie() -> Trie {
    Trie { root: Node::newNode(), size: 0 }
}

impl Trie {
    /// Insert insert a key.
    pub fn Insert(&mut self, key: &str) {
        let mut curr = &mut self.root;
        for v in key.chars() {
            curr = curr.child.entry(v).or_insert_with(Node::newNode);
        }
        if !curr.exists {
            // increment when new rune child is added.
            self.size += 1;
            curr.exists = true;
        }
        // value is stored for retrieval in future.
        curr.value = key.to_string();
    }

    /// PrefixMatch - prefix match.
    pub fn PrefixMatch(&self, key: &str) -> Vec<String> {
        match self.findNode(key) {
            None => Vec::new(),
            Some(node) => self.Walk(node),
        }
    }

    /// Walk the tree.
    pub fn Walk(&self, root: &Node) -> Vec<String> {
        let mut ret: Vec<String> = Vec::new();
        if root.exists {
            ret.push(root.value.clone());
        }
        for v in root.child.values() {
            ret.extend(self.Walk(v));
        }
        ret
    }

    /// find nodes corresponding to key.
    pub fn findNode(&self, key: &str) -> Option<&Node> {
        let mut node = &self.root;
        for v in key.chars() {
            match node.child.get(&v) {
                None => return None,
                Some(n) => node = n,
            }
        }
        Some(node)
    }

    /// Root returns the root node.
    pub fn Root(&self) -> &Node {
        &self.root
    }

    /// Size returns the number of keys in the tree.
    pub fn Size(&self) -> usize {
        self.size
    }
}
