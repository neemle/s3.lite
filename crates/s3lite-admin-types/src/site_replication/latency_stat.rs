use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// LatencyStat represents a latency measurement (current, average and maximum).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LatencyStat {
    #[serde(rename = "curr", with = "crate::bucket_targets::admin_duration_ns")]
    pub curr: Duration, // current latency
    #[serde(rename = "avg", with = "crate::bucket_targets::admin_duration_ns")]
    pub avg: Duration, // average latency
    #[serde(rename = "max", with = "crate::bucket_targets::admin_duration_ns")]
    pub max: Duration, // maximum latency
}

impl crate::LatencyStat {
/// Appends the encoding to `bytes`; writing into memory cannot fail.
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 3);
        remaining = msgp::append_string(remaining, "Curr");
        remaining = msgp::append_duration(remaining, self.curr.as_nanos() as i64);
        remaining = msgp::append_string(remaining, "Avg");
        remaining = msgp::append_duration(remaining, self.avg.as_nanos() as i64);
        remaining = msgp::append_string(remaining, "Max");
        remaining = msgp::append_duration(remaining, self.max.as_nanos() as i64);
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
                "Curr" | "curr" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Curr"])?;
                    self.curr = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                "Avg" | "avg" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Avg"])?;
                    self.avg = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                "Max" | "max" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Max"])?;
                    self.max = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
