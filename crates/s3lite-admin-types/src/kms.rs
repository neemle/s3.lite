#![warn(unused_must_use)]
//! madmin-go v3 kms-commands.go types (+ the `KMS` info struct from info-commands.go).
use s3lite_time::Timestamp;
use crate::prelude::*;

/// KMSStatus contains various informations about
/// the KMS connected to a s3.lite server - like
/// the endpoint, the latency and the default key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSStatus {
    #[serde(rename = "name")]
    pub name: String, // Name or type of the KMS
    #[serde(rename = "default-key-id")]
    pub default_key_id: String, // The key ID used when no explicit key is specified
    #[serde(rename = "endpoints")]
    pub endpoints: HashMap<String, super::ItemState>, // List of KMS endpoints and their status (online/offline)
    #[serde(rename = "state")]
    pub state: KMSState, // Current KMS server state
}

/// KMSState is a KES server status snapshot (Go: no json tags, so the keys are the field names; durations are ns).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSState {
    #[serde(rename = "Version")]
    pub version: String,
    #[serde(rename = "KeyStoreLatency")]
    pub key_store_latency: i64,
    #[serde(rename = "KeyStoreReachable")]
    pub key_store_reachable: bool,
    #[serde(rename = "KeystoreAvailable")]
    pub keystore_available: bool,
    #[serde(rename = "OS")]
    pub os: String,
    #[serde(rename = "Arch")]
    pub arch: String,
    #[serde(rename = "UpTime")]
    pub up_time: i64,
    #[serde(rename = "CPUs")]
    pub cp_us: i64,
    #[serde(rename = "UsableCPUs")]
    pub usable_cp_us: i64,
    #[serde(rename = "HeapAlloc")]
    pub heap_alloc: u64,
    #[serde(rename = "StackAlloc")]
    pub stack_alloc: u64,
}

/// KMSKeyStatus contains some status information about a KMS master key.
/// The s3.lite server tries to access the KMS and perform encryption and
/// decryption operations. If the s3.lite server can access the KMS and
/// all master key operations succeed it returns a status containing only
/// the master key ID but no error.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSKeyStatus {
    #[serde(rename = "key-id")]
    pub key_id: String,
    #[serde(rename = "encryption-error", skip_serializing_if = "String::is_empty")]
    pub encryption_err: String, // An empty error == success
    #[serde(rename = "decryption-error", skip_serializing_if = "String::is_empty")]
    pub decryption_err: String, // An empty error == success
}

/// KMSMetrics contains metrics about the KMS.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSMetrics {
    #[serde(rename = "kes_req_success")]
    pub req_ok: i64,
    #[serde(rename = "kes_req_error")]
    pub req_err: i64,
    #[serde(rename = "kes_req_failure")]
    pub req_fail: i64,
    #[serde(rename = "kes_system_num_cpu")]
    pub cp_us: i32,
    #[serde(rename = "kes_system_num_cpu_used")]
    pub usable_cp_us: i32,
    #[serde(rename = "kes_system_mem_heap_used")]
    pub heap_alloc: i64,
    #[serde(rename = "kes_system_mem_stack_used")]
    pub stack_alloc: i64,
    #[serde(rename = "kes_system_up_time")]
    pub up_time: i64,
    #[serde(rename = "kes_http_response_time")]
    pub latency_histogram: Vec<KMSLatencyHistogram>,
}

/// KMSLatencyHistogram is a bucket of the KMS latency histogram.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSLatencyHistogram {
    #[serde(rename = "duration")]
    pub duration: Duration,
    #[serde(rename = "total")]
    pub total: i64,
}

/// KMSAPI describes a KMS API.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSAPI {
    #[serde(rename = "Method")]
    pub method: String,
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "MaxBody")]
    pub max_body: i64,
    #[serde(rename = "Timeout")]
    pub timeout: i64,
}

/// KMSVersion contains version information about the KMS.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSVersion {
    #[serde(rename = "version")]
    pub version: String,
}

/// KMSKeyInfo contains key metadata
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMSKeyInfo {
    #[serde(rename = "createdAt")]
    pub created_at: Timestamp,
    #[serde(rename = "createdBy")]
    pub created_by: String,
    #[serde(rename = "name")]
    pub name: String,
}

/// KMS contains KMS status information (info-commands.go).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KMS {
    #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(rename = "encrypt", skip_serializing_if = "String::is_empty")]
    pub encrypt: String,
    #[serde(rename = "decrypt", skip_serializing_if = "String::is_empty")]
    pub decrypt: String,
    #[serde(rename = "endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "version", skip_serializing_if = "String::is_empty")]
    pub version: String,
}
