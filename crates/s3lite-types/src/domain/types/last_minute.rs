//! PORT OF go-src/cmd/last-minute.go (208 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};
use std::time::Duration;

//go:generate msgp -file=$GOFILE -unexported

use s3lite_admin_types as admin_types;

pub(crate) const SIZE_LESS_THAN1_KI_B: usize = 0;
pub(crate) const SIZE_LESS_THAN1_MI_B: usize = 1;
pub(crate) const SIZE_LESS_THAN10_MI_B: usize = 2;
pub(crate) const SIZE_LESS_THAN100_MI_B: usize = 3;
pub(crate) const SIZE_LESS_THAN1_GI_B: usize = 4;
pub(crate) const SIZE_GREATER_THAN1_GI_B: usize = 5;
// Add new entries here

pub(crate) const SIZE_LAST_ELEM_MARKER: usize = 6;

// sizeToTag converts a size to a tag.
pub(crate) fn size_to_tag(size: i64) -> usize {
    if size < 1024 {
        SIZE_LESS_THAN1_KI_B
    } else if size < 1024 * 1024 {
        SIZE_LESS_THAN1_MI_B
    } else if size < 10 * 1024 * 1024 {
        SIZE_LESS_THAN10_MI_B
    } else if size < 100 * 1024 * 1024 {
        SIZE_LESS_THAN100_MI_B
    } else if size < 1024 * 1024 * 1024 {
        SIZE_LESS_THAN1_GI_B
    } else {
        SIZE_GREATER_THAN1_GI_B
    }
}

pub(crate) fn size_tag_to_string(tag: usize) -> String {
    match tag {
        SIZE_LESS_THAN1_KI_B => "LESS_THAN_1_KiB".to_string(),
        SIZE_LESS_THAN1_MI_B => "LESS_THAN_1_MiB".to_string(),
        SIZE_LESS_THAN10_MI_B => "LESS_THAN_10_MiB".to_string(),
        SIZE_LESS_THAN100_MI_B => "LESS_THAN_100_MiB".to_string(),
        SIZE_LESS_THAN1_GI_B => "LESS_THAN_1_GiB".to_string(),
        SIZE_GREATER_THAN1_GI_B => "GREATER_THAN_1_GiB".to_string(),
        _ => "unknown".to_string(),
    }
}

// AccElem holds information for calculating an average value
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct AccElem {
    #[serde(rename = "Total")]
    pub total: i64,
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "N")]
    pub n: i64,
}

impl AccElem {
    // Add a duration to a single element.
    pub fn add(&mut self, dur: Duration) {
        // NOTE: std Duration cannot be negative, so the Go `if dur < 0 { dur = 0 }` clamp is implicit.
        self.total += dur.as_nanos() as i64;
        self.n += 1;
    }

    // Merge b into a.
    pub fn merge(&mut self, other: AccElem) {
        self.n += other.n;
        self.total += other.total;
        self.size += other.size;
    }

    // Avg returns average time spent.
    pub fn avg(&self) -> Duration {
        if self.n >= 1 && self.total > 0 {
            return Duration::from_nanos((self.total / self.n) as u64);
        }
        Duration::from_nanos(0)
    }

    // asTimedAction returns the element as a admin_types.TimedAction.
    pub fn as_timed_action(&self) -> admin_types::TimedAction {
        admin_types::TimedAction {
            acc_time: self.total as u64,
            count: self.n as u64,
            bytes: self.size as u64,
            ..Default::default()
        }
    }
}

// [60]AccElem (serde only derives arrays up to 32 elements)
mod acc_elem60 {
    use super::AccElem;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(elements: &[AccElem; 60], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(elements.iter())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[AccElem; 60], D::Error> {
        let elements: Vec<AccElem> = Vec::deserialize(deserializer)?;
        elements.try_into()
            .map_err(|_| serde::de::Error::custom("expected 60 elements"))
    }
}

// lastMinuteLatency keeps track of last minute latency.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename = "lastMinuteLatency")]
pub struct LastMinuteLatency {
    #[serde(rename = "Totals")]
    #[serde(with = "acc_elem60")]
    pub totals: [AccElem; 60],
    #[serde(rename = "LastSec")]
    pub last_sec: i64,
}

impl Default for LastMinuteLatency {
    fn default() -> Self {
        LastMinuteLatency {
            totals: [AccElem::default(); 60],
            last_sec: 0,
        }
    }
}

impl LastMinuteLatency {
    // Merge data of two lastMinuteLatency structure
    pub fn merge(mut self, mut other: LastMinuteLatency) -> LastMinuteLatency {
        let mut merged = LastMinuteLatency::default();
        let latency = &mut self;
        if latency.last_sec > other.last_sec {
            other.forward_to(latency.last_sec);
            merged.last_sec = latency.last_sec;
        } else {
            latency.forward_to(other.last_sec);
            merged.last_sec = other.last_sec;
        }

        for i in 0..merged.totals.len() {
            merged.totals[i] = AccElem {
                total: latency.totals[i].total + other.totals[i].total,
                n: latency.totals[i].n + other.totals[i].n,
                size: latency.totals[i].size + other.totals[i].size,
            };
        }
        merged
    }

    // Add  a new duration data
    pub fn add(&mut self, duration: Duration) {
        let sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.forward_to(sec);
        let win_idx = sec % 60;
        self.totals[win_idx as usize].add(duration);
        self.last_sec = sec;
    }

    // Add  a new duration data
    pub fn add_all(&mut self, sec: i64, element: AccElem) {
        self.forward_to(sec);
        let win_idx = sec % 60;
        self.totals[win_idx as usize].merge(element);
        self.last_sec = sec;
    }

    // Merge all recorded latencies of last minute into one
    pub fn get_total(&mut self) -> AccElem {
        let mut res = AccElem::default();
        let sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.forward_to(sec);
        for element in self.totals.iter() {
            res.merge(*element);
        }
        res
    }

    // forwardTo time t, clearing any entries in between.
    pub fn forward_to(&mut self, timestamp: i64) {
        if self.last_sec >= timestamp {
            return;
        }
        if timestamp - self.last_sec >= 60 {
            self.totals = [AccElem::default(); 60];
            return;
        }
        while self.last_sec != timestamp {
            // Clear next element.
            let index = (self.last_sec + 1) % 60;
            self.totals[index as usize] = AccElem::default();
            self.last_sec += 1;
        }
    }
}

// LastMinuteHistogram keeps track of last minute sizes added.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LastMinuteHistogram(pub [LastMinuteLatency; SIZE_LAST_ELEM_MARKER]);

impl LastMinuteHistogram {
    // Merge safely merges two LastMinuteHistogram structures into one
    pub fn merge(&self, other: LastMinuteHistogram) -> LastMinuteHistogram {
        let mut merged = LastMinuteHistogram::default();
        for i in 0..self.0.len() {
            merged.0[i] = self.0[i].merge(other.0[i]);
        }
        merged
    }

    // Add latency t from object with the specified size.
    pub fn add_entry(&mut self, size: i64, duration: Duration) {
        self.0[size_to_tag(size)].add(duration);
    }

    // GetAvgData will return the average for each bucket from the last time minute.
    // The number of objects is also included.
    pub(crate) fn get_avg_data(&mut self) -> [AccElem; SIZE_LAST_ELEM_MARKER] {
        let mut res = [AccElem::default(); SIZE_LAST_ELEM_MARKER];
        for (i, element) in self.0.iter_mut().enumerate() {
            res[i] = element.get_total();
        }
        res
    }
}
