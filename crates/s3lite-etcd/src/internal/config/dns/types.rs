//! PORT OF go-src/internal/config/dns/types.go (57 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;

pub const DEFAULT_TTL: u32 = 30;
pub const DEFAULT_CONTEXT_TIMEOUT: Duration = Duration::from_mins(5);

// helper for serde: Go's `omitempty`
pub fn omitempty<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

// SrvRecord - represents a DNS service record
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SrvRecord {
    #[serde(rename = "host", default, skip_serializing_if = "omitempty")]
    pub host: String,
    // json.Number
    #[serde(rename = "port", default, skip_serializing_if = "Option::is_none")]
    pub port: Option<serde_json::Number>,
    #[serde(rename = "priority", default, skip_serializing_if = "omitempty")]
    pub priority: i64,
    #[serde(rename = "weight", default, skip_serializing_if = "omitempty")]
    pub weight: i64,
    #[serde(rename = "text", default, skip_serializing_if = "omitempty")]
    pub text: String,
    #[serde(rename = "mail", default, skip_serializing_if = "omitempty")]
    pub mail: bool, // Be an MX record. Priority becomes Preference.
    #[serde(rename = "ttl", default, skip_serializing_if = "omitempty")]
    pub ttl: u32,

    // Holds info about when the entry was created first.
    #[serde(rename = "creationDate", default)]
    pub creation_date: Timestamp,

    // When a SRV record with a "Host: IP-address" is added, we synthesize
    // a srv.Target domain name.  Normally we convert the full Key where
    // the record lives to a DNS name and use this as the srv.Target. When
    // TargetStrip > 0 we strip the left most TargetStrip labels from the
    // DNS name.
    #[serde(rename = "targetstrip", default, skip_serializing_if = "omitempty")]
    pub target_strip: i64,

    // Group is used to group (or *not* to group) different services
    // together. Services with an identical Group are returned in
    // the same answer.
    #[serde(rename = "group", default, skip_serializing_if = "omitempty")]
    pub group: String,

    // Key carries the original key used during Put().
    #[serde(skip)]
    pub key: String,
}
