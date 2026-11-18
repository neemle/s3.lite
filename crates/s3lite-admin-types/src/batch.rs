//! madmin-go shim: batch.go (batch job types)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use super::*;

// BatchJobType type to refer to the different types of batch jobs.
// Backed by a `&'static str` so the constants below can be used as match patterns
// (unknown values coming off the wire are leaked once; they are tiny and rare).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BatchJobType(pub &'static str);

impl Default for BatchJobType {
    fn default() -> Self {
        BatchJobType("")
    }
}

impl BatchJobType {
    pub fn string(&self) -> String {
        self.0.to_string()
    }

    pub fn as_str(&self) -> &str {
        self.0
    }

    fn intern(text: &str) -> BatchJobType {
        match text {
            "replicate" => BATCH_JOB_REPLICATE,
            "keyrotate" => BATCH_JOB_KEY_ROTATE,
            "expire" => BATCH_JOB_EXPIRE,
            "catalog" => BATCH_JOB_CATALOG,
            "" => BatchJobType(""),
            other => BatchJobType(Box::leak(other.to_string().into_boxed_str())),
        }
    }
}

impl std::fmt::Display for BatchJobType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&str> for BatchJobType {
    fn from(text: &str) -> Self {
        BatchJobType::intern(text)
    }
}

impl From<&String> for BatchJobType {
    fn from(text: &String) -> Self {
        BatchJobType::intern(text)
    }
}

impl From<String> for BatchJobType {
    fn from(text: String) -> Self {
        BatchJobType::intern(&text)
    }
}

impl PartialEq<str> for BatchJobType {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for BatchJobType {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for BatchJobType {
    fn eq(&self, other: &String) -> bool {
        self.0 == other.as_str()
    }
}

impl Serialize for BatchJobType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for BatchJobType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(BatchJobType::intern(&text))
    }
}

// BatchJobReplicate batch job type for replication
pub const BATCH_JOB_REPLICATE: BatchJobType = BatchJobType("replicate");
// BatchJobKeyRotate batch job type for key rotation
pub const BATCH_JOB_KEY_ROTATE: BatchJobType = BatchJobType("keyrotate");
// BatchJobExpire batch job type for expiry
pub const BATCH_JOB_EXPIRE: BatchJobType = BatchJobType("expire");
// BatchJobCatalog batch job type for catalog
pub const BATCH_JOB_CATALOG: BatchJobType = BatchJobType("catalog");

// SupportedJobTypes supported job types
pub const SUPPORTED_JOB_TYPES: [BatchJobType; 4] = [BATCH_JOB_REPLICATE, BATCH_JOB_KEY_ROTATE, BATCH_JOB_EXPIRE, BATCH_JOB_CATALOG];

// BatchJobResult returned by StartBatchJob
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BatchJobResult {
    #[serde(rename = "id", default)]
    pub id: String,
    #[serde(rename = "type", default)]
    pub type_: BatchJobType,
    #[serde(rename = "user", default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(rename = "started", default)]
    pub started: Timestamp,
    #[serde(rename = "elapsed", default, skip_serializing_if = "is_zero_duration", with = "super::trace::go_duration")]
    pub elapsed: std::time::Duration,
}

fn is_zero_duration(duration: &std::time::Duration) -> bool {
    duration.is_zero()
}

// ListBatchJobsResult returned by ListBatchJobs
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListBatchJobsResult {
    // Go appends to a nil slice: no jobs is `"jobs": null`
    #[serde(rename = "jobs", default, serialize_with = "crate::gomap::null_if_empty_vec", deserialize_with = "crate::gomap::vec_null_ok")]
    pub jobs: Vec<BatchJobResult>,
}

// BatchJobStatus returned by DescribeBatchJob / BatchJobStatus
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobStatus {
    #[serde(rename = "LastMetric", default)]
    pub last_metric: JobMetric,
}

// BatchJobRequest is the generic request/response envelope used by StartBatchJob/DescribeBatchJob.
// TODO(port): the Go client sends raw YAML for job definitions; the server side decodes it itself.
