use std::collections::{BTreeMap, HashMap};

/// ClaimsLookup - read access to a claims map (HashMap or serde_json::Map).
pub trait ClaimsLookup {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value>;
}

impl ClaimsLookup for HashMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}

impl ClaimsLookup for BTreeMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}

impl ClaimsLookup for serde_json::Map<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}
