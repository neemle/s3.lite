use crate::internal::bucket::object::lock::lock::lock_object::is_empty_mode;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::object::lock::lock::RetMode;
use crate::internal::bucket::object::lock::lock::RetentionDate;

/// ObjectRetention specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutObjectRetention.html
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "Retention")]
pub struct ObjectRetention {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    #[serde(rename = "Mode", default, skip_serializing_if = "is_empty_mode")]
    pub mode: RetMode,
    #[serde(rename = "RetainUntilDate", default)]
    pub retain_until_date: RetentionDate,
}

impl std::fmt::Display for ObjectRetention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mode: {}, RetainUntilDate: {:?}", self.mode, self.retain_until_date.time)
    }
}
