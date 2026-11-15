//! PORT OF go-src/internal/config/dns/types.go (57 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

pub const defaultTTL: u32 = 30;
pub const defaultContextTimeout: Duration = Duration::from_secs(5 * 60);

// helper for serde: Go's `omitempty`
pub fn omitempty<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

// SrvRecord - represents a DNS service record
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SrvRecord {
    #[serde(rename = "host", default, skip_serializing_if = "omitempty")]
    pub Host: String,
    // json.Number
    #[serde(rename = "port", default, skip_serializing_if = "Option::is_none")]
    pub Port: Option<serde_json::Number>,
    #[serde(rename = "priority", default, skip_serializing_if = "omitempty")]
    pub Priority: i64,
    #[serde(rename = "weight", default, skip_serializing_if = "omitempty")]
    pub Weight: i64,
    #[serde(rename = "text", default, skip_serializing_if = "omitempty")]
    pub Text: String,
    #[serde(rename = "mail", default, skip_serializing_if = "omitempty")]
    pub Mail: bool, // Be an MX record. Priority becomes Preference.
    #[serde(rename = "ttl", default, skip_serializing_if = "omitempty")]
    pub TTL: u32,

    // Holds info about when the entry was created first.
    #[serde(rename = "creationDate", default)]
    pub CreationDate: Timestamp,

    // When a SRV record with a "Host: IP-address" is added, we synthesize
    // a srv.Target domain name.  Normally we convert the full Key where
    // the record lives to a DNS name and use this as the srv.Target. When
    // TargetStrip > 0 we strip the left most TargetStrip labels from the
    // DNS name.
    #[serde(rename = "targetstrip", default, skip_serializing_if = "omitempty")]
    pub TargetStrip: i64,

    // Group is used to group (or *not* to group) different services
    // together. Services with an identical Group are returned in
    // the same answer.
    #[serde(rename = "group", default, skip_serializing_if = "omitempty")]
    pub Group: String,

    // Key carries the original key used during Put().
    #[serde(skip)]
    pub Key: String,
}
