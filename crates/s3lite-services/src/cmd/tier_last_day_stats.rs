//! PORT OF go-src/cmd/tier-last-day-stats.go (120 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::{TimeZone, Timelike, Utc};

// Copyright (c) 2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "time"
// "madmin-go/v3"
use crate::admin_types;

// time.Time.IsZero(): year 1, Jan 1 00:00:00 UTC
fn timestamp_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

// zero time.Time{}
fn time_zero() -> Timestamp {
    Timestamp(Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).unwrap())
}

//go:generate msgp -file=$GOFILE -unexported

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename = "lastDayTierStats")]
pub struct LastDayTierStats {
    #[serde(rename = "Bins")]
    pub bins: [TierStats; 24],
    #[serde(rename = "UpdatedAt")]
    pub updated_at: Timestamp,
}

impl Default for LastDayTierStats {
    fn default() -> Self {
        LastDayTierStats {
            bins: std::array::from_fn(|_| TierStats::default()),
            updated_at: time_zero(),
        }
    }
}

impl LastDayTierStats {
    pub(crate) fn add_stats(&mut self, ts: TierStats) {
        let now = Timestamp::now();
        self.forward_to(now);

        let now_idx = now.hour() as usize;
        self.bins[now_idx] = self.bins[now_idx].add(ts);
    }

    // forwardTo moves time to t, clearing entries between last update and t.
    pub fn forward_to(&mut self, mut timestamp: Timestamp) {
        if timestamp_is_zero(&timestamp) {
            timestamp = Timestamp::now();
        }

        let since = (timestamp - self.updated_at).num_milliseconds() as f64 / 3_600_000.0; // t.Sub(l.UpdatedAt).Hours()
        // within the hour since l.UpdatedAt
        if since < 1.0 {
            return;
        }

        let (index, mut last_idx) = (timestamp.hour() as usize, self.updated_at.hour() as usize);

        self.updated_at = timestamp; // update to the latest time index

        if since >= 24.0 {
            self.bins = std::array::from_fn(|_| TierStats::default());
            return;
        }

        while last_idx != index {
            last_idx = (last_idx + 1) % 24;
            self.bins[last_idx] = TierStats::default();
        }
    }

    pub fn clone(&self) -> LastDayTierStats {
        let mut clone = LastDayTierStats {
            updated_at: self.updated_at,
            ..Default::default()
        };
        clone.bins.clone_from_slice(&self.bins[..]);
        clone
    }

    pub fn merge(&self, other: LastDayTierStats) -> LastDayTierStats {
        let mut merged = LastDayTierStats::default();
        let mut cl = self.clone();
        let mut cm = other.clone();

        if cl.updated_at > cm.updated_at {
            cm.forward_to(cl.updated_at);
            merged.updated_at = cl.updated_at;
        } else {
            cl.forward_to(cm.updated_at);
            merged.updated_at = cm.updated_at;
        }

        for i in 0..cl.bins.len() {
            merged.bins[i] = cl.bins[i].add(cm.bins[i].clone());
        }

        merged
    }
}

// DailyAllTierStats is used to aggregate last day tier stats across s3.lite servers
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DailyAllTierStats(pub HashMap<String, LastDayTierStats>);

impl std::ops::Deref for DailyAllTierStats {
    type Target = HashMap<String, LastDayTierStats>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for DailyAllTierStats {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl DailyAllTierStats {
    pub fn merge(&mut self, other: &DailyAllTierStats) {
        for (tier, state) in other.0.iter() {
            let current = self.0.get(tier).cloned().unwrap_or_default();
            self.0.insert(tier.clone(), current.merge(state.clone()));
        }
    }

    pub fn add_to_tier_info(&self, mut tier_infos: Vec<admin_types::TierInfo>) -> Vec<admin_types::TierInfo> {
        for i in 0..tier_infos.len() {
            let Some(lst) = self.0.get(&tier_infos[i].name) else { continue };
            for (hr, state) in lst.bins.iter().enumerate() {
                tier_infos[i].daily_stats.bins[hr] = admin_types::TierStats {
                    total_size: state.total_size,
                    num_versions: state.num_versions,
                    num_objects: state.num_objects,
                };
            }
            tier_infos[i].daily_stats.updated_at = lst.updated_at;
        }
        tier_infos
    }
}

#[cfg(test)]
mod tests;
