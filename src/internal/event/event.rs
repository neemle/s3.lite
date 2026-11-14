//! PORT OF go-src/internal/event/event.go (102 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::madmin; // github.com/minio/madmin-go/v3

// NamespaceFormat - namespace log format used in some event targets.
pub const NamespaceFormat: &str = "namespace";

// AccessFormat - access log format used in some event targets.
pub const AccessFormat: &str = "access";

// AMZTimeFormat - event time format.
pub const AMZTimeFormat: &str = "2006-01-02T15:04:05.000Z";

// AMZTimeFormatChrono - AMZTimeFormat as a chrono format string (the Go layout is not a chrono format).
pub const AMZTimeFormatChrono: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";

// StoreExtension - file extension of an event file in store
pub const StoreExtension: &str = ".event";

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

// Identity represents access key who caused the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    #[serde(rename = "principalId")]
    pub PrincipalID: String,
}

// Bucket represents bucket metadata of the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "ownerIdentity")]
    pub OwnerIdentity: Identity,
    #[serde(rename = "arn")]
    pub ARN: String,
}

// Object represents object metadata of the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Object {
    #[serde(rename = "key")]
    pub Key: String,
    #[serde(rename = "size", default, skip_serializing_if = "is_zero_i64")]
    pub Size: i64,
    #[serde(rename = "eTag", default, skip_serializing_if = "String::is_empty")]
    pub ETag: String,
    #[serde(rename = "contentType", default, skip_serializing_if = "String::is_empty")]
    pub ContentType: String,
    #[serde(rename = "userMetadata", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_map")]
    pub UserMetadata: HashMap<String, String>,
    #[serde(rename = "versionId", default, skip_serializing_if = "String::is_empty")]
    pub VersionID: String,
    #[serde(rename = "sequencer")]
    pub Sequencer: String,
}

// Metadata represents event metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    #[serde(rename = "s3SchemaVersion")]
    pub SchemaVersion: String,
    #[serde(rename = "configurationId")]
    pub ConfigurationID: String,
    #[serde(rename = "bucket")]
    pub Bucket: Bucket,
    #[serde(rename = "object")]
    pub Object: Object,
}

// Source represents client information who triggered the event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    #[serde(rename = "host")]
    pub Host: String,
    #[serde(rename = "port")]
    pub Port: String,
    #[serde(rename = "userAgent")]
    pub UserAgent: String,
}

// encoding/json writes map keys sorted.
fn sorted_map<S: serde::Serializer>(m: &HashMap<String, String>, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.collect_map(m.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// Event represents event notification information defined in
// http://docs.aws.amazon.com/AmazonS3/latest/dev/notification-content-structure.html.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "eventVersion")]
    pub EventVersion: String,
    #[serde(rename = "eventSource")]
    pub EventSource: String,
    #[serde(rename = "awsRegion")]
    pub AwsRegion: String,
    #[serde(rename = "eventTime")]
    pub EventTime: String,
    #[serde(rename = "eventName")]
    pub EventName: Name,
    #[serde(rename = "userIdentity")]
    pub UserIdentity: Identity,
    #[serde(rename = "requestParameters", serialize_with = "sorted_map")]
    pub RequestParameters: HashMap<String, String>,
    #[serde(rename = "responseElements", serialize_with = "sorted_map")]
    pub ResponseElements: HashMap<String, String>,
    #[serde(rename = "s3")]
    pub S3: Metadata,
    #[serde(rename = "source")]
    pub Source: Source,
    #[serde(skip)] // json:"-"
    pub Type: madmin::TraceType,
}

impl Event {
    // Mask returns the type as mask.
    pub fn Mask(&self) -> u64 {
        self.EventName.Mask()
    }
}

// Log represents event information for some event targets.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Log {
    pub EventName: Name,
    pub Key: String,
    pub Records: Vec<Event>,
}

impl crate::internal::pubsub::Maskable for Event {
    fn Mask(&self) -> u64 {
        Event::Mask(self)
    }
}
