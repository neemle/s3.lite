//! PORT OF go-src/cmd/tier-last-day-stats.go (120 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Timelike, Utc};

// Copyright (c) 2022 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

// "time"
// "github.com/minio/madmin-go/v3"
use crate::madmin;

// time.Time.IsZero(): year 1, Jan 1 00:00:00 UTC
fn time_IsZero(t: &crate::domain::kernel::gotime::Time) -> bool {
    t.IsZero()
}

// zero time.Time{}
fn time_Zero() -> crate::domain::kernel::gotime::Time {
    crate::domain::kernel::gotime::Time(Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).unwrap())
}

//go:generate msgp -file=$GOFILE -unexported

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct lastDayTierStats {
    pub Bins: [tierStats; 24],
    pub UpdatedAt: crate::domain::kernel::gotime::Time,
}

impl Default for lastDayTierStats {
    fn default() -> Self {
        lastDayTierStats {
            Bins: std::array::from_fn(|_| tierStats::default()),
            UpdatedAt: time_Zero(),
        }
    }
}

impl lastDayTierStats {
    pub fn addStats(&mut self, ts: tierStats) {
        let now = crate::domain::kernel::gotime::Now();
        self.forwardTo(now);

        let nowIdx = now.hour() as usize;
        self.Bins[nowIdx] = self.Bins[nowIdx].add(ts);
    }

    // forwardTo moves time to t, clearing entries between last update and t.
    pub fn forwardTo(&mut self, mut t: crate::domain::kernel::gotime::Time) {
        if time_IsZero(&t) {
            t = crate::domain::kernel::gotime::Now();
        }

        let since = (t - self.UpdatedAt).num_milliseconds() as f64 / 3_600_000.0; // t.Sub(l.UpdatedAt).Hours()
        // within the hour since l.UpdatedAt
        if since < 1.0 {
            return;
        }

        let (idx, mut lastIdx) = (t.hour() as usize, self.UpdatedAt.hour() as usize);

        self.UpdatedAt = t; // update to the latest time index

        if since >= 24.0 {
            self.Bins = std::array::from_fn(|_| tierStats::default());
            return;
        }

        while lastIdx != idx {
            lastIdx = (lastIdx + 1) % 24;
            self.Bins[lastIdx] = tierStats::default();
        }
    }

    pub fn clone(&self) -> lastDayTierStats {
        let mut clone = lastDayTierStats {
            UpdatedAt: self.UpdatedAt,
            ..Default::default()
        };
        clone.Bins.clone_from_slice(&self.Bins[..]);
        clone
    }

    pub fn merge(&self, m: lastDayTierStats) -> lastDayTierStats {
        let mut merged = lastDayTierStats::default();
        let mut cl = self.clone();
        let mut cm = m.clone();

        if cl.UpdatedAt > cm.UpdatedAt {
            cm.forwardTo(cl.UpdatedAt);
            merged.UpdatedAt = cl.UpdatedAt;
        } else {
            cl.forwardTo(cm.UpdatedAt);
            merged.UpdatedAt = cm.UpdatedAt;
        }

        for i in 0..cl.Bins.len() {
            merged.Bins[i] = cl.Bins[i].add(cm.Bins[i].clone());
        }

        merged
    }
}

// DailyAllTierStats is used to aggregate last day tier stats across MinIO servers
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DailyAllTierStats(pub HashMap<String, lastDayTierStats>);

impl std::ops::Deref for DailyAllTierStats {
    type Target = HashMap<String, lastDayTierStats>;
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
    pub fn merge(&mut self, m: &DailyAllTierStats) {
        for (tier, st) in m.0.iter() {
            let cur = self.0.get(tier).cloned().unwrap_or_default();
            self.0.insert(tier.clone(), cur.merge(st.clone()));
        }
    }

    pub fn addToTierInfo(&self, mut tierInfos: Vec<madmin::TierInfo>) -> Vec<madmin::TierInfo> {
        for i in 0..tierInfos.len() {
            let lst = match self.0.get(&tierInfos[i].Name) {
                Some(v) => v,
                None => continue,
            };
            for (hr, st) in lst.Bins.iter().enumerate() {
                tierInfos[i].DailyStats.Bins[hr] = madmin::TierStats {
                    TotalSize: st.TotalSize,
                    NumVersions: st.NumVersions,
                    NumObjects: st.NumObjects,
                };
            }
            tierInfos[i].DailyStats.UpdatedAt = lst.UpdatedAt;
        }
        tierInfos
    }
}
