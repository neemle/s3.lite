//! PORT OF go-src/cmd/last-minute.go (208 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::Duration;

//go:generate msgp -file=$GOFILE -unexported

use s3lite_madmin as madmin;

pub const sizeLessThan1KiB: usize = 0;
pub const sizeLessThan1MiB: usize = 1;
pub const sizeLessThan10MiB: usize = 2;
pub const sizeLessThan100MiB: usize = 3;
pub const sizeLessThan1GiB: usize = 4;
pub const sizeGreaterThan1GiB: usize = 5;
// Add new entries here

pub const sizeLastElemMarker: usize = 6;

// sizeToTag converts a size to a tag.
pub fn sizeToTag(size: i64) -> usize {
    if size < 1024 {
        sizeLessThan1KiB
    } else if size < 1024 * 1024 {
        sizeLessThan1MiB
    } else if size < 10 * 1024 * 1024 {
        sizeLessThan10MiB
    } else if size < 100 * 1024 * 1024 {
        sizeLessThan100MiB
    } else if size < 1024 * 1024 * 1024 {
        sizeLessThan1GiB
    } else {
        sizeGreaterThan1GiB
    }
}

pub fn sizeTagToString(tag: usize) -> String {
    match tag {
        sizeLessThan1KiB => "LESS_THAN_1_KiB".to_string(),
        sizeLessThan1MiB => "LESS_THAN_1_MiB".to_string(),
        sizeLessThan10MiB => "LESS_THAN_10_MiB".to_string(),
        sizeLessThan100MiB => "LESS_THAN_100_MiB".to_string(),
        sizeLessThan1GiB => "LESS_THAN_1_GiB".to_string(),
        sizeGreaterThan1GiB => "GREATER_THAN_1_GiB".to_string(),
        _ => "unknown".to_string(),
    }
}

// AccElem holds information for calculating an average value
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct AccElem {
    pub Total: i64,
    pub Size: i64,
    pub N: i64,
}

impl AccElem {
    // Add a duration to a single element.
    pub fn add(&mut self, dur: Duration) {
        // NOTE: std Duration cannot be negative, so the Go `if dur < 0 { dur = 0 }` clamp is implicit.
        self.Total += dur.as_nanos() as i64;
        self.N += 1;
    }

    // Merge b into a.
    pub fn merge(&mut self, b: AccElem) {
        self.N += b.N;
        self.Total += b.Total;
        self.Size += b.Size;
    }

    // Avg returns average time spent.
    pub fn avg(&self) -> Duration {
        if self.N >= 1 && self.Total > 0 {
            return Duration::from_nanos((self.Total / self.N) as u64);
        }
        Duration::from_nanos(0)
    }

    // asTimedAction returns the element as a madmin.TimedAction.
    pub fn asTimedAction(&self) -> madmin::TimedAction {
        madmin::TimedAction {
            AccTime: self.Total as u64,
            Count: self.N as u64,
            Bytes: self.Size as u64,
            ..Default::default()
        }
    }
}

// [60]AccElem (serde only derives arrays up to 32 elements)
mod accElem60 {
    use super::AccElem;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(a: &[AccElem; 60], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(a.iter())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[AccElem; 60], D::Error> {
        let v: Vec<AccElem> = Vec::deserialize(d)?;
        v.try_into()
            .map_err(|_| serde::de::Error::custom("expected 60 elements"))
    }
}

// lastMinuteLatency keeps track of last minute latency.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct lastMinuteLatency {
    #[serde(with = "accElem60")]
    pub Totals: [AccElem; 60],
    pub LastSec: i64,
}

impl Default for lastMinuteLatency {
    fn default() -> Self {
        lastMinuteLatency {
            Totals: [AccElem::default(); 60],
            LastSec: 0,
        }
    }
}

impl lastMinuteLatency {
    // Merge data of two lastMinuteLatency structure
    pub fn merge(mut self, mut o: lastMinuteLatency) -> lastMinuteLatency {
        let mut merged = lastMinuteLatency::default();
        let l = &mut self;
        if l.LastSec > o.LastSec {
            o.forwardTo(l.LastSec);
            merged.LastSec = l.LastSec;
        } else {
            l.forwardTo(o.LastSec);
            merged.LastSec = o.LastSec;
        }

        for i in 0..merged.Totals.len() {
            merged.Totals[i] = AccElem {
                Total: l.Totals[i].Total + o.Totals[i].Total,
                N: l.Totals[i].N + o.Totals[i].N,
                Size: l.Totals[i].Size + o.Totals[i].Size,
            };
        }
        merged
    }

    // Add  a new duration data
    pub fn add(&mut self, t: Duration) {
        let sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.forwardTo(sec);
        let winIdx = sec % 60;
        self.Totals[winIdx as usize].add(t);
        self.LastSec = sec;
    }

    // Add  a new duration data
    pub fn addAll(&mut self, sec: i64, a: AccElem) {
        self.forwardTo(sec);
        let winIdx = sec % 60;
        self.Totals[winIdx as usize].merge(a);
        self.LastSec = sec;
    }

    // Merge all recorded latencies of last minute into one
    pub fn getTotal(&mut self) -> AccElem {
        let mut res = AccElem::default();
        let sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.forwardTo(sec);
        for elem in self.Totals.iter() {
            res.merge(*elem);
        }
        res
    }

    // forwardTo time t, clearing any entries in between.
    pub fn forwardTo(&mut self, t: i64) {
        if self.LastSec >= t {
            return;
        }
        if t - self.LastSec >= 60 {
            self.Totals = [AccElem::default(); 60];
            return;
        }
        while self.LastSec != t {
            // Clear next element.
            let idx = (self.LastSec + 1) % 60;
            self.Totals[idx as usize] = AccElem::default();
            self.LastSec += 1;
        }
    }
}

// LastMinuteHistogram keeps track of last minute sizes added.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LastMinuteHistogram(pub [lastMinuteLatency; sizeLastElemMarker]);

impl LastMinuteHistogram {
    // Merge safely merges two LastMinuteHistogram structures into one
    pub fn Merge(&self, o: LastMinuteHistogram) -> LastMinuteHistogram {
        let mut merged = LastMinuteHistogram::default();
        for i in 0..self.0.len() {
            merged.0[i] = self.0[i].merge(o.0[i]);
        }
        merged
    }

    // Add latency t from object with the specified size.
    pub fn Add(&mut self, size: i64, t: Duration) {
        self.0[sizeToTag(size)].add(t);
    }

    // GetAvgData will return the average for each bucket from the last time minute.
    // The number of objects is also included.
    pub fn GetAvgData(&mut self) -> [AccElem; sizeLastElemMarker] {
        let mut res = [AccElem::default(); sizeLastElemMarker];
        for (i, elem) in self.0.iter_mut().enumerate() {
            res[i] = elem.getTotal();
        }
        res
    }
}
