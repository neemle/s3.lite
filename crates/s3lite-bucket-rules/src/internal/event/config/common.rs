use crate::internal::event::config::s3_duplicate::s3_key_is_empty;
use crate::internal::event::name::Name;
use serde::{Deserialize, Serialize};
use crate::internal::event::config::S3Key;

// common - represents common elements inside <QueueConfiguration>, <CloudFunctionConfiguration>
// and <TopicConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "common")]
pub struct Common {
    #[serde(rename = "Id", default)]
    pub id: String,
    #[serde(rename = "Filter", default, skip_serializing_if = "s3_key_is_empty")]
    pub filter: S3Key,
    #[serde(rename = "Event", default)]
    pub events: Vec<Name>,
}
