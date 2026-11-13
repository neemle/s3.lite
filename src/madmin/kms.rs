#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
//! madmin-go v3 kms-commands.go types (+ the `KMS` info struct from info-commands.go).
use crate::prelude::*;
use chrono::{DateTime, Utc};

/// KMSStatus contains various informations about
/// the KMS connected to a MinIO server - like
/// the endpoint, the latency and the default key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSStatus {
    #[serde(rename = "name")]
    pub Name: String, // Name or type of the KMS
    #[serde(rename = "default-key-id")]
    pub DefaultKeyID: String, // The key ID used when no explicit key is specified
    #[serde(rename = "endpoints")]
    pub Endpoints: HashMap<String, super::ItemState>, // List of KMS endpoints and their status (online/offline)
}

/// KMSKeyStatus contains some status information about a KMS master key.
/// The MinIO server tries to access the KMS and perform encryption and
/// decryption operations. If the MinIO server can access the KMS and
/// all master key operations succeed it returns a status containing only
/// the master key ID but no error.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSKeyStatus {
    #[serde(rename = "key-id")]
    pub KeyID: String,
    #[serde(rename = "encryption-error", skip_serializing_if = "String::is_empty")]
    pub EncryptionErr: String, // An empty error == success
    #[serde(rename = "decryption-error", skip_serializing_if = "String::is_empty")]
    pub DecryptionErr: String, // An empty error == success
}

/// KMSMetrics contains metrics about the KMS.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSMetrics {
    #[serde(rename = "kes_req_success")]
    pub ReqOK: i64,
    #[serde(rename = "kes_req_error")]
    pub ReqErr: i64,
    #[serde(rename = "kes_req_failure")]
    pub ReqFail: i64,
    #[serde(rename = "kes_cpus")]
    pub CPUs: i32,
    #[serde(rename = "kes_usable_cpus")]
    pub UsableCPUs: i32,
    #[serde(rename = "kes_heap_alloc")]
    pub HeapAlloc: i64,
    #[serde(rename = "kes_stack_alloc")]
    pub StackAlloc: i64,
    #[serde(rename = "kes_uptime")]
    pub UpTime: i64,
    #[serde(rename = "latency_histogram")]
    pub LatencyHistogram: Vec<KMSLatencyHistogram>,
}

/// KMSLatencyHistogram is a bucket of the KMS latency histogram.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSLatencyHistogram {
    #[serde(rename = "duration")]
    pub Duration: Duration,
    #[serde(rename = "total")]
    pub Total: i64,
}

/// KMSAPI describes a KMS API.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSAPI {
    #[serde(rename = "method")]
    pub Method: String,
    #[serde(rename = "path")]
    pub Path: String,
    #[serde(rename = "max_body")]
    pub MaxBody: i64,
    #[serde(rename = "timeout")]
    pub Timeout: i64,
}

/// KMSVersion contains version information about the KMS.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSVersion {
    #[serde(rename = "version")]
    pub Version: String,
}

/// KMSKeyInfo contains key metadata
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSKeyInfo {
    #[serde(rename = "createdAt")]
    pub CreatedAt: DateTime<Utc>,
    #[serde(rename = "createdBy")]
    pub CreatedBy: String,
    #[serde(rename = "name")]
    pub Name: String,
}

/// KMS contains KMS status information (info-commands.go).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMS {
    #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
    pub Status: String,
    #[serde(rename = "encrypt", skip_serializing_if = "String::is_empty")]
    pub Encrypt: String,
    #[serde(rename = "decrypt", skip_serializing_if = "String::is_empty")]
    pub Decrypt: String,
    #[serde(rename = "endpoint", skip_serializing_if = "String::is_empty")]
    pub Endpoint: String,
    #[serde(rename = "version", skip_serializing_if = "String::is_empty")]
    pub Version: String,
}
