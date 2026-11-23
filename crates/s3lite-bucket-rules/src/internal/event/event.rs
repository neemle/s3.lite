//! PORT OF go-src/internal/event/event.go (102 lines)
#![warn(unused_must_use)]
use crate::internal::event::name::Name;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::admin_types; // madmin-go/v3

// NamespaceFormat - namespace log format used in some event targets.
pub const NAMESPACE_FORMAT: &str = "namespace";

// AccessFormat - access log format used in some event targets.
pub const ACCESS_FORMAT: &str = "access";

// AMZTimeFormatChrono - AMZTimeFormat as a chrono format string (the Go layout is not a chrono format).
pub const AMZ_TIME_FORMAT_CHRONO: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";

// StoreExtension - file extension of an event file in store
pub const STORE_EXTENSION: &str = ".event";

fn is_zero_i64(number: &i64) -> bool {
    *number == 0
}

// Identity represents access key who caused the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    #[serde(rename = "principalId")]
    pub principal_id: String,
}

// Bucket represents bucket metadata of the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "ownerIdentity")]
    pub owner_identity: Identity,
    #[serde(rename = "arn")]
    pub arn: String,
}

// Object represents object metadata of the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Object {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "size", default, skip_serializing_if = "is_zero_i64")]
    pub size: i64,
    #[serde(rename = "eTag", default, skip_serializing_if = "String::is_empty")]
    pub e_tag: String,
    #[serde(rename = "contentType", default, skip_serializing_if = "String::is_empty")]
    pub content_type: String,
    #[serde(rename = "userMetadata", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_map")]
    pub user_metadata: HashMap<String, String>,
    #[serde(rename = "versionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
    #[serde(rename = "sequencer")]
    pub sequencer: String,
}

// Metadata represents event metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    #[serde(rename = "s3SchemaVersion")]
    pub schema_version: String,
    #[serde(rename = "configurationId")]
    pub configuration_id: String,
    #[serde(rename = "bucket")]
    pub bucket: Bucket,
    #[serde(rename = "object")]
    pub object: Object,
}

// Source represents client information who triggered the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "port")]
    pub port: String,
    #[serde(rename = "userAgent")]
    pub user_agent: String,
}

// encoding/json writes map keys sorted.
fn sorted_map<S: serde::Serializer>(map: &HashMap<String, String>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// Event represents event notification information defined in
// http://docs.aws.amazon.com/AmazonS3/latest/dev/notification-content-structure.html.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "eventVersion")]
    pub event_version: String,
    #[serde(rename = "eventSource")]
    pub event_source: String,
    #[serde(rename = "awsRegion")]
    pub aws_region: String,
    #[serde(rename = "eventTime")]
    pub event_time: String,
    #[serde(rename = "eventName")]
    pub event_name: Name,
    #[serde(rename = "userIdentity")]
    pub user_identity: Identity,
    #[serde(rename = "requestParameters", serialize_with = "sorted_map")]
    pub request_parameters: HashMap<String, String>,
    #[serde(rename = "responseElements", serialize_with = "sorted_map")]
    pub response_elements: HashMap<String, String>,
    #[serde(rename = "s3")]
    pub s3: Metadata,
    #[serde(rename = "source")]
    pub source: Source,
    #[serde(skip)] // json:"-"
    pub type_: admin_types::TraceType,
}

impl Event {
    // Mask returns the type as mask.
    pub fn mask(&self) -> u64 {
        self.event_name.mask()
    }
}

// Log represents event information for some event targets.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Log {
    #[serde(rename = "EventName")]
    pub event_name: Name,
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "Records")]
    pub records: Vec<Event>,
}

impl crate::internal::pubsub::Maskable for Event {
    fn mask(&self) -> u64 {
        Event::mask(self)
    }
}
