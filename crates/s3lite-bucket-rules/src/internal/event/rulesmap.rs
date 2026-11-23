//! PORT OF go-src/internal/event/rulesmap.go (84 lines)
#![warn(unused_must_use)]
use crate::internal::event::{name, rules};
use crate::internal::event::name::Name;
use crate::internal::event::rules::Rules;
use crate::internal::event::targetid::TargetID;
use crate::internal::event::targetidset::TargetIDSet;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

// RulesMap - map of rules for every event name.
// (Go: map[Name]Rules)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RulesMap(pub HashMap<Name, Rules>);

impl std::ops::Deref for RulesMap {
    type Target = HashMap<Name, Rules>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for RulesMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl RulesMap {
    // make(RulesMap)
    pub fn new() -> RulesMap {
        RulesMap(HashMap::new())
    }

    // add - adds event names, prefixes, suffixes and target ID to rules map.
    pub fn add(&mut self, event_names: &[Name], pattern: &str, target_id: TargetID) {
        let mut rules = Rules::new();
        rules.add_entry(pattern, target_id);

        for event_name in event_names {
            for name in event_name.expand() {
                let current = self.0.get(&name).cloned().unwrap_or_default();
                self.0.insert(name, current.union(&rules));
            }
        }
    }

    // Clone - returns copy of this rules map.
    pub fn duplicate(&self) -> RulesMap {
        let mut rules_map_copy = RulesMap::new();

        for (event_name, rules) in self.0.iter() {
            rules_map_copy.0.insert(*event_name, rules.duplicate());
        }

        rules_map_copy
    }

    // Add - adds given rules map.
    pub fn add_entry(&mut self, rules_map2: RulesMap) {
        for (event_name, rules) in rules_map2.0.iter() {
            let current = self.0.get(event_name).cloned().unwrap_or_default();
            self.0.insert(*event_name, rules.union(&current));
        }
    }

    // Remove - removes given rules map.
    pub fn remove_entries(&mut self, rules_map2: &RulesMap) {
        let keys: Vec<Name> = self.0.keys().copied().collect();
        for event_name in keys {
            let rules = self.0.get(&event_name).cloned().unwrap_or_default();
            let other = rules_map2.0.get(&event_name).cloned().unwrap_or_default();
            let nr = rules.difference(&other);
            if nr.len() != 0 {
                self.0.insert(event_name, nr);
            } else {
                self.0.remove(&event_name);
            }
        }
    }

    // MatchSimple - returns true if matching object name and event name in rules map.
    pub fn match_simple(&self, event_name: Name, object_name: &str) -> bool {
        self.0.get(&event_name).cloned().unwrap_or_default().match_simple(object_name)
    }

    // Match - returns TargetIDSet matching object name and event name in rules map.
    pub fn match_(&self, event_name: Name, object_name: &str) -> TargetIDSet {
        self.0.get(&event_name).cloned().unwrap_or_default().match_(object_name)
    }
}

// NewRulesMap - creates new rules map with given values.
pub fn new_rules_map(event_names: &[Name], pattern: &str, target_id: TargetID) -> RulesMap {
    // If pattern is empty, add '*' wildcard to match all.
    let mut pattern = pattern;
    if pattern == "" {
        pattern = "*";
    }

    let mut rules_map = RulesMap::new();
    rules_map.add(event_names, pattern, target_id);
    rules_map
}
