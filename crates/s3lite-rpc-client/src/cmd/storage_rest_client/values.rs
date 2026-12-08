use std::collections::HashMap;

// ---- url.Values helpers (the reference net/url) ----
// TODO(port): replace by crate-wide url.Values equivalent if one exists.
#[derive(Clone, Default)]
pub struct Values(pub HashMap<String, Vec<String>>);

impl Values {
pub fn new() -> Values {
        Values(HashMap::new())
    }

pub fn set(&mut self, key: &str, value: &str) {
        self.0.insert(key.to_string(), vec![value.to_string()]);
    }
}
