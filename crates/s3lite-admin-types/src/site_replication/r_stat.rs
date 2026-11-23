use crate::ser_go_float;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// Site replication metrics
// ---------------------------------------------------------------------------------------------

/// RStat - has replication error stats
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RStat {
    #[serde(rename = "count", serialize_with = "ser_go_float")]
    pub count: f64,
    #[serde(rename = "bytes")]
    pub bytes: i64,
}

impl RStat {
// Add two RStat
    pub fn add_entry(&self, stat: RStat) -> RStat {
        RStat { count: self.count + stat.count, bytes: self.bytes + stat.bytes }
    }
}

// PORTED(msgp): admin_types.RStat / admin_types.TimedErrStats / admin_types.LatencyStat. UNVERIFIED: the madmin-go module
// (v3.0.110) is not vendored in go-src, so the wire names are the Go field names (RStat: Count, Bytes;
// TimedErrStats: LastMinute, LastHour, Totals, ErrCounts; LatencyStat: Curr, Avg, Max). The decoders also
// accept the json tag spelling of these fields. Field order and types come from the Rust port of the module.
impl crate::RStat {
/// Appends the encoding to `buffer`; writing into memory cannot fail.
    pub fn encode_msg(&self, buffer: Vec<u8>) -> Vec<u8> {
        let mut output = buffer;
        output = msgp::append_map_header(output, 2);
        output = msgp::append_string(output, "Count");
        output = msgp::append_float64(output, self.count);
        output = msgp::append_string(output, "Bytes");
        output = msgp::append_int64(output, self.bytes);
        output
    }

pub fn marshal_msg(&self, buffer: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(buffer))
    }

pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Count" | "count" => {
                    let (value, rest) = msgp::wrap(msgp::read_float64_bytes(bts), &["Count"])?;
                    self.count = value;
                    bts = rest;
                }
                "Bytes" | "bytes" => {
                    let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bts), &["Bytes"])?;
                    self.bytes = value;
                    bts = rest;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
