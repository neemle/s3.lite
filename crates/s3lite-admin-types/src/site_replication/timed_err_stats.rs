use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::r_stat::RStat;

/// TimedErrStats has failed replication stats across time windows
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimedErrStats {
    #[serde(rename = "lastMinute")]
    pub last_minute: RStat,
    #[serde(rename = "lastHour")]
    pub last_hour: RStat,
    #[serde(rename = "totals")]
    pub totals: RStat,
    // ErrCounts is a map of error codes to count of errors since server start - tracks
    // only AccessDenied errors for now.
    #[serde(rename = "errCounts", skip_serializing_if = "HashMap::is_empty")]
    pub err_counts: HashMap<String, i32>,
}

impl TimedErrStats {
// Add returns a new TimedErrStats with the sum of both.
    pub fn add_entry(&self, other: TimedErrStats) -> TimedErrStats {
        let mut merged: HashMap<String, i32> = HashMap::new();
        for (k, value) in self.err_counts.iter() {
            merged.insert(k.clone(), *value);
        }
        for (k, value) in other.err_counts.iter() {
            *merged.entry(k.clone()).or_insert(0) += *value;
        }
        TimedErrStats {
            last_minute: self.last_minute.add_entry(other.last_minute.clone()),
            last_hour: self.last_hour.add_entry(other.last_hour.clone()),
            totals: self.totals.add_entry(other.totals),
            err_counts: merged,
        }
    }
}

impl crate::TimedErrStats {
/// Appends the encoding to `bytes`; writing into memory cannot fail.
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "LastMinute");
        remaining = self.last_minute.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "LastHour");
        remaining = self.last_hour.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "Totals");
        remaining = self.totals.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "ErrCounts");
        remaining = msgp::append_map_header(remaining, self.err_counts.len() as u32);
        for (k, value) in self.err_counts.iter() {
            remaining = msgp::append_string(remaining, k);
            remaining = msgp::append_int(remaining, *value as i64);
        }
        remaining
    }

pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "LastMinute" | "lastMinute" => bytes = msgp::wrap(self.last_minute.unmarshal_msg(bytes), &["LastMinute"])?,
                "LastHour" | "lastHour" => bytes = msgp::wrap(self.last_hour.unmarshal_msg(bytes), &["LastHour"])?,
                "Totals" | "totals" => bytes = msgp::wrap(self.totals.unmarshal_msg(bytes), &["Totals"])?,
                "ErrCounts" | "errCounts" => bytes = self.unmarshal_err_counts(bytes)?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }

// unmarshalErrCounts decodes the error counts; a nil map decodes as an empty one here (the Rust field has no nil)
    fn unmarshal_err_counts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        self.err_counts.clear();
        if msgp::is_nil(bytes) {
            return msgp::wrap(msgp::read_nil_bytes(bytes), &["ErrCounts"]);
        }
        let (mut entries, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["ErrCounts"])?;
        while entries > 0 {
            entries -= 1;
            let (k, r2) = msgp::wrap(msgp::read_string_bytes(rest), &["ErrCounts"])?;
            let (value, r3) = msgp::wrap(msgp::read_int_bytes(r2), &["ErrCounts", &k])?;
            self.err_counts.insert(k, value as i32);
            rest = r3;
        }
        Ok(rest)
    }
}
