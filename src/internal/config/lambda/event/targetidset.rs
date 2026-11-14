//! PORT OF go-src/internal/config/lambda/event/targetidset.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// TargetIDSet - Set representation of TargetIDs.
// (Go: map[TargetID]struct{})
pub type TargetIDSet = HashSet<TargetID>;

// Methods of TargetIDSet are provided via this extension trait (type alias can't carry inherent impls).
pub trait TargetIDSetExt {
    fn IsEmpty(&self) -> bool;
    fn Clone(&self) -> TargetIDSet;
    fn add(&mut self, targetID: TargetID);
    fn Union(&self, sset: &TargetIDSet) -> TargetIDSet;
    fn Difference(&self, sset: &TargetIDSet) -> TargetIDSet;
}

impl TargetIDSetExt for TargetIDSet {
    // IsEmpty returns true if the set is empty.
    fn IsEmpty(&self) -> bool {
        self.len() == 0
    }

    // Clone - returns copy of this set.
    fn Clone(&self) -> TargetIDSet {
        let mut setCopy = NewTargetIDSet(vec![]);
        setCopy.extend(self.iter().cloned());
        setCopy
    }

    // add - adds TargetID to the set.
    fn add(&mut self, targetID: TargetID) {
        self.insert(targetID);
    }

    // Union - returns union with given set as new set.
    fn Union(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = TargetIDSetExt::Clone(self);

        for k in sset.iter() {
            nset.add(k.clone());
        }

        nset
    }

    // Difference - returns difference with given set as new set.
    fn Difference(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = NewTargetIDSet(vec![]);
        for k in self.iter() {
            if !sset.contains(k) {
                nset.add(k.clone());
            }
        }

        nset
    }
}

// NewTargetIDSet - creates new TargetID set with given TargetIDs.
pub fn NewTargetIDSet(targetIDs: Vec<TargetID>) -> TargetIDSet {
    let mut set: TargetIDSet = HashSet::new();
    for targetID in targetIDs {
        set.add(targetID);
    }
    set
}
