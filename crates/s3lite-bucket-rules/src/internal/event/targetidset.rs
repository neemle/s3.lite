//! PORT OF go-src/internal/event/targetidset.go (67 lines)
#![warn(unused_must_use)]
use crate::internal::event::targetid::TargetID;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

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
    pub fn duplicate(&self) -> TargetIDSet {
        let mut set_copy = new_target_id_set(&[]);
        // maps.Copy(setCopy, set)
        for k in self.0.iter() {
            set_copy.0.insert(k.clone());
        }
        set_copy
    }

    // add - adds TargetID to the set.
    pub fn add(&mut self, target_id: TargetID) {
        self.0.insert(target_id);
    }

    // Union - returns union with given set as new set.
    pub fn union(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = self.duplicate();

        for k in sset.0.iter() {
            nset.add(k.clone());
        }

        nset
    }

    // Difference - returns difference with given set as new set.
    pub fn difference(&self, sset: &TargetIDSet) -> TargetIDSet {
        let mut nset = new_target_id_set(&[]);
        for k in self.0.iter() {
            if !sset.0.contains(k) {
                nset.add(k.clone());
            }
        }

        nset
    }
}

// NewTargetIDSet - creates new TargetID set with given TargetIDs.
pub fn new_target_id_set(target_i_ds: &[TargetID]) -> TargetIDSet {
    let mut set = TargetIDSet(HashSet::new());
    for target_id in target_i_ds {
        set.add(target_id.clone());
    }
    set
}
