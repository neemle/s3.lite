//! PORT OF go-src/internal/event/rulesmap.go (84 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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
    pub fn add(&mut self, eventNames: &[Name], pattern: &str, targetID: TargetID) {
        let mut rules = Rules::new();
        rules.Add(pattern, targetID);

        for eventName in eventNames {
            for name in eventName.Expand() {
                let cur = self.0.get(&name).cloned().unwrap_or_default();
                self.0.insert(name, cur.Union(&rules));
            }
        }
    }

    // Clone - returns copy of this rules map.
    pub fn Clone(&self) -> RulesMap {
        let mut rulesMapCopy = RulesMap::new();

        for (eventName, rules) in self.0.iter() {
            rulesMapCopy.0.insert(*eventName, rules.Clone());
        }

        rulesMapCopy
    }

    // Add - adds given rules map.
    pub fn Add(&mut self, rulesMap2: RulesMap) {
        for (eventName, rules) in rulesMap2.0.iter() {
            let cur = self.0.get(eventName).cloned().unwrap_or_default();
            self.0.insert(*eventName, rules.Union(&cur));
        }
    }

    // Remove - removes given rules map.
    pub fn Remove(&mut self, rulesMap2: &RulesMap) {
        let keys: Vec<Name> = self.0.keys().cloned().collect();
        for eventName in keys {
            let rules = self.0.get(&eventName).cloned().unwrap_or_default();
            let other = rulesMap2.0.get(&eventName).cloned().unwrap_or_default();
            let nr = rules.Difference(&other);
            if nr.len() != 0 {
                self.0.insert(eventName, nr);
            } else {
                self.0.remove(&eventName);
            }
        }
    }

    // MatchSimple - returns true if matching object name and event name in rules map.
    pub fn MatchSimple(&self, eventName: Name, objectName: &str) -> bool {
        self.0.get(&eventName).cloned().unwrap_or_default().MatchSimple(objectName)
    }

    // Match - returns TargetIDSet matching object name and event name in rules map.
    pub fn Match(&self, eventName: Name, objectName: &str) -> TargetIDSet {
        self.0.get(&eventName).cloned().unwrap_or_default().Match(objectName)
    }
}

// NewRulesMap - creates new rules map with given values.
pub fn NewRulesMap(eventNames: &[Name], pattern: &str, targetID: TargetID) -> RulesMap {
    // If pattern is empty, add '*' wildcard to match all.
    let mut pattern = pattern;
    if pattern == "" {
        pattern = "*";
    }

    let mut rulesMap = RulesMap::new();
    rulesMap.add(eventNames, pattern, targetID);
    rulesMap
}
