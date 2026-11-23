//! PORT OF go-src/internal/event/rules.go (113 lines)
#![warn(unused_must_use)]
use crate::internal::event::targetid::TargetID;
use crate::internal::event::targetidset::{TargetIDSet, new_target_id_set};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::pkg::wildcard; // pkg/wildcard

// NewPattern - create new pattern for prefix/suffix.
pub fn new_pattern(prefix: &str, suffix: &str) -> String {
    let mut prefix = prefix.to_string();
    let mut suffix = suffix.to_string();
    let mut pattern = String::new();

    if prefix != "" {
        if !prefix.ends_with('*') {
            prefix += "*";
        }

        pattern = prefix;
    }

    if suffix != "" {
        if !suffix.starts_with('*') {
            suffix = "*".to_string() + &suffix;
        }

        pattern += &suffix;
    }

    pattern = pattern.replace("**", "*");

    pattern
}

// Rules - event rules
// (Go: map[string]TargetIDSet)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rules(pub HashMap<String, TargetIDSet>);

impl std::ops::Deref for Rules {
    type Target = HashMap<String, TargetIDSet>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Rules {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Rules {
    // make(Rules)
    pub fn new() -> Rules {
        Rules(HashMap::new())
    }

    // Add - adds pattern and target ID.
    pub fn add_entry(&mut self, pattern: &str, target_id: TargetID) {
        let current = self.0.get(pattern).cloned().unwrap_or_default();
        self.0.insert(pattern.to_string(), new_target_id_set(&[target_id]).union(&current));
    }

    // MatchSimple - returns true one of the matching object name in rules.
    pub fn match_simple(&self, object_name: &str) -> bool {
        for pattern in self.0.keys() {
            if wildcard::match_simple(pattern, object_name) {
                return true;
            }
        }
        false
    }

    // Match - returns TargetIDSet matching object name in rules.
    pub fn match_(&self, object_name: &str) -> TargetIDSet {
        let mut target_i_ds = new_target_id_set(&[]);

        for (pattern, target_id_set) in self.0.iter() {
            if wildcard::match_simple(pattern, object_name) {
                target_i_ds = target_i_ds.union(target_id_set);
            }
        }

        target_i_ds
    }

    // Clone - returns copy of this rules.
    pub fn duplicate(&self) -> Rules {
        let mut rules_copy = Rules::new();

        for (pattern, target_id_set) in self.0.iter() {
            rules_copy.0.insert(pattern.clone(), target_id_set.duplicate());
        }

        rules_copy
    }

    // Union - returns union with given rules as new rules.
    pub fn union(&self, rules2: &Rules) -> Rules {
        let mut nrules = self.duplicate();

        for (pattern, target_id_set) in rules2.0.iter() {
            let current = nrules.0.get(pattern).cloned().unwrap_or_default();
            nrules.0.insert(pattern.clone(), current.union(target_id_set));
        }

        nrules
    }

    // Difference - returns difference with given rules as new rules.
    pub fn difference(&self, rules2: &Rules) -> Rules {
        let mut nrules = Rules::new();

        for (pattern, target_id_set) in self.0.iter() {
            let other = rules2.0.get(pattern).cloned().unwrap_or_default();
            let nv = target_id_set.difference(&other);
            if nv.len() > 0 {
                nrules.0.insert(pattern.clone(), nv);
            }
        }

        nrules
    }
}
