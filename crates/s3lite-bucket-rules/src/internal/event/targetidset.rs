//! PORT OF go-src/internal/event/targetidset.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// TargetIDSet - Set representation of TargetIDs.
// (Go: map[TargetID]struct{})
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetIDSet(pub HashSet<TargetID>);

impl std::ops::Deref for TargetIDSet {
    type Target = HashSet<TargetID>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for TargetIDSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl TargetIDSet {
    // Clone - returns copy of this set.
    pub fn Clone(&self) -> TargetIDSet {
        let mut setCopy = NewTargetIDSet(&[]);
        // maps.Copy(setCopy, set)
        for k in self.0.iter() {
            setCopy.0.insert(k.clone());
        }
        setCopy
    }

    // add - adds TargetID to the set.
    pub fn add(&mut self, targetID: TargetID) {
        self.0.insert(targetID);
    }

    // Union - returns union with given set as new set.
    pub fn Union(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = self.Clone();

        for k in sset.0.iter() {
            nset.add(k.clone());
        }

        nset
    }

    // Difference - returns difference with given set as new set.
    pub fn Difference(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = NewTargetIDSet(&[]);
        for k in self.0.iter() {
            if !sset.0.contains(k) {
                nset.add(k.clone());
            }
        }

        nset
    }
}

// NewTargetIDSet - creates new TargetID set with given TargetIDs.
pub fn NewTargetIDSet(targetIDs: &[TargetID]) -> TargetIDSet {
    let mut set = TargetIDSet(HashSet::new());
    for targetID in targetIDs {
        set.add(targetID.clone());
    }
    set
}
