//! PORT OF go-src/internal/event/rules.go (113 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::pkg::wildcard; // github.com/pgsty/silo-pkg/v3/wildcard

// NewPattern - create new pattern for prefix/suffix.
pub fn NewPattern(prefix: &str, suffix: &str) -> String {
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
    pub fn Add(&mut self, pattern: &str, targetID: TargetID) {
        let cur = self.0.get(pattern).cloned().unwrap_or_default();
        self.0.insert(pattern.to_string(), NewTargetIDSet(&[targetID]).Union(&cur));
    }

    // MatchSimple - returns true one of the matching object name in rules.
    pub fn MatchSimple(&self, objectName: &str) -> bool {
        for pattern in self.0.keys() {
            if wildcard::MatchSimple(pattern, objectName) {
                return true;
            }
        }
        false
    }

    // Match - returns TargetIDSet matching object name in rules.
    pub fn Match(&self, objectName: &str) -> TargetIDSet {
        let mut targetIDs = NewTargetIDSet(&[]);

        for (pattern, targetIDSet) in self.0.iter() {
            if wildcard::MatchSimple(pattern, objectName) {
                targetIDs = targetIDs.Union(targetIDSet);
            }
        }

        targetIDs
    }

    // Clone - returns copy of this rules.
    pub fn Clone(&self) -> Rules {
        let mut rulesCopy = Rules::new();

        for (pattern, targetIDSet) in self.0.iter() {
            rulesCopy.0.insert(pattern.clone(), targetIDSet.Clone());
        }

        rulesCopy
    }

    // Union - returns union with given rules as new rules.
    pub fn Union(&self, rules2: &Rules) -> Rules {
        let mut nrules = self.Clone();

        for (pattern, targetIDSet) in rules2.0.iter() {
            let cur = nrules.0.get(pattern).cloned().unwrap_or_default();
            nrules.0.insert(pattern.clone(), cur.Union(targetIDSet));
        }

        nrules
    }

    // Difference - returns difference with given rules as new rules.
    pub fn Difference(&self, rules2: &Rules) -> Rules {
        let mut nrules = Rules::new();

        for (pattern, targetIDSet) in self.0.iter() {
            let other = rules2.0.get(pattern).cloned().unwrap_or_default();
            let nv = targetIDSet.Difference(&other);
            if nv.len() > 0 {
                nrules.0.insert(pattern.clone(), nv);
            }
        }

        nrules
    }
}
