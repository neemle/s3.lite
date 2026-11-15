//! madmin-go shim: batch.go (batch job types)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use chrono::{DateTime, Utc};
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
    pub fn String(&self) -> String {
        self.0.to_string()
    }

    pub fn as_str(&self) -> &str {
        self.0
    }

    fn intern(s: &str) -> BatchJobType {
        match s {
            "replicate" => BatchJobReplicate,
            "keyrotate" => BatchJobKeyRotate,
            "expire" => BatchJobExpire,
            "catalog" => BatchJobCatalog,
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
    fn from(s: &str) -> Self {
        BatchJobType::intern(s)
    }
}

impl From<&String> for BatchJobType {
    fn from(s: &String) -> Self {
        BatchJobType::intern(s)
    }
}

impl From<String> for BatchJobType {
    fn from(s: String) -> Self {
        BatchJobType::intern(&s)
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
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for BatchJobType {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(BatchJobType::intern(&s))
    }
}

// BatchJobReplicate batch job type for replication
pub const BatchJobReplicate: BatchJobType = BatchJobType("replicate");
// BatchJobKeyRotate batch job type for key rotation
pub const BatchJobKeyRotate: BatchJobType = BatchJobType("keyrotate");
// BatchJobExpire batch job type for expiry
pub const BatchJobExpire: BatchJobType = BatchJobType("expire");
// BatchJobCatalog batch job type for catalog
pub const BatchJobCatalog: BatchJobType = BatchJobType("catalog");

// SupportedJobTypes supported job types
pub const SupportedJobTypes: [BatchJobType; 4] = [BatchJobReplicate, BatchJobKeyRotate, BatchJobExpire, BatchJobCatalog];

// BatchJobResult returned by StartBatchJob
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BatchJobResult {
    #[serde(rename = "id", default)]
    pub ID: String,
    #[serde(rename = "type", default)]
    pub Type: BatchJobType,
    #[serde(rename = "user", default, skip_serializing_if = "String::is_empty")]
    pub User: String,
    #[serde(rename = "started", default)]
    pub Started: crate::domain::kernel::gotime::Time,
    #[serde(rename = "elapsed", default, skip_serializing_if = "is_zero_duration", with = "super::trace::go_duration")]
    pub Elapsed: std::time::Duration,
}

fn is_zero_duration(d: &std::time::Duration) -> bool {
    d.is_zero()
}

// ListBatchJobsResult returned by ListBatchJobs
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListBatchJobsResult {
    // Go appends to a nil slice: no jobs is `"jobs": null`
    #[serde(rename = "jobs", default, serialize_with = "crate::madmin::gomap::null_if_empty_vec", deserialize_with = "crate::madmin::gomap::vec_null_ok")]
    pub Jobs: Vec<BatchJobResult>,
}

// BatchJobStatus returned by DescribeBatchJob / BatchJobStatus
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobStatus {
    #[serde(rename = "LastMetric", default)]
    pub LastMetric: JobMetric,
}

// BatchJobRequest is the generic request/response envelope used by StartBatchJob/DescribeBatchJob.
// TODO(port): the Go client sends raw YAML for job definitions; the server side decodes it itself.
