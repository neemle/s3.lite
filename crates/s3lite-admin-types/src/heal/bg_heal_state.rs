use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::zero_usize::{merge_set, push_missing};
use crate::heal::set_status::SetStatus;
use crate::heal::mrf_status::MRFStatus;

// BgHealState represents the status of the background heal
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BgHealState {
    // List of offline endpoints with no background heal state info
    #[serde(rename = "offline_nodes", default, serialize_with = "crate::users::ser_vec_nil", deserialize_with = "crate::users::de_vec_nil")]
    pub offline_endpoints: Vec<String>,
    // Total items scanned by the continuous background healing
    #[serde(rename = "ScannedItemsCount", default)]
    pub scanned_items_count: i64,
    // Disks currently in heal states
    #[serde(rename = "HealDisks", default, serialize_with = "crate::users::ser_vec_nil", deserialize_with = "crate::users::de_vec_nil")]
    pub heal_disks: Vec<String>,
    // SetStatus contains information for each set
    #[serde(rename = "sets", default)]
    pub sets: Vec<SetStatus>,
    // Endpoint -> MRF Status
    #[serde(rename = "mrf", default, serialize_with = "crate::users::ser_hmap_nil", deserialize_with = "crate::users::de_hmap_nil")]
    pub mrf: HashMap<String, MRFStatus>,
    // Parity per storageclass
    #[serde(rename = "sc_parity", default)]
    pub sc_parity: HashMap<String, usize>,
}

impl BgHealState {
// Merge other BgHealState (typically from peers) into this one
    pub fn merge(&mut self, others: &[BgHealState]) {
        for other in others {
            self.scanned_items_count += other.scanned_items_count;
            push_missing(&mut self.heal_disks, &other.heal_disks);
            push_missing(&mut self.offline_endpoints, &other.offline_endpoints);
            for (k, value) in &other.mrf {
                let entry = self.mrf.entry(k.clone()).or_default();
                entry.bytes_healed += value.bytes_healed;
                entry.items_healed += value.items_healed;
            }
            for (k, value) in &other.sc_parity {
                self.sc_parity.entry(k.clone()).or_insert(*value);
            }
            for set in &other.sets {
                merge_set(&mut self.sets, set);
            }
        }
        self.sets.sort_by(|left, right| left.id.cmp(&right.id));
    }
}
