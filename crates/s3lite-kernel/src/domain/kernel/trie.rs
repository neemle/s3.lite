//! pkg shim `trie` (owner: G5) -- pkg/trie
#![warn(unused_must_use)]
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
    pub fn new_node() -> Node {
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
pub fn new_trie() -> Trie {
    Trie { root: Node::new_node(), size: 0 }
}

impl Trie {
    /// Insert insert a key.
    pub fn insert(&mut self, key: &str) {
        let mut curr = &mut self.root;
        for character in key.chars() {
            curr = curr.child.entry(character).or_insert_with(Node::new_node);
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
    pub fn prefix_match(&self, key: &str) -> Vec<String> {
        self.find_node(key).map_or_else(Vec::new, |node| self.walk(node))
    }

    /// Walk the tree.
    pub fn walk(&self, root: &Node) -> Vec<String> {
        let mut ret: Vec<String> = Vec::new();
        if root.exists {
            ret.push(root.value.clone());
        }
        for child in root.child.values() {
            ret.extend(self.walk(child));
        }
        ret
    }

    /// find nodes corresponding to key.
    pub fn find_node(&self, key: &str) -> Option<&Node> {
        let mut node = &self.root;
        for character in key.chars() {
            {
                let n = node.child.get(&character)?;
                node = n
            }
        }
        Some(node)
    }

    /// Root returns the root node.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Size returns the number of keys in the tree.
    pub fn size(&self) -> usize {
        self.size
    }
}
