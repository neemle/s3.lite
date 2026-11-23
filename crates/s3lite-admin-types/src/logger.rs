#![warn(unused_must_use)]
//! madmin-go v3 `logger` package: `logger/log` (console/server log entries) and `logger/audit`
//! (audit log entries), plus the `LogKind` / `LogMask` helpers from the admin_types root package
//! (re-exported from `info.rs` so `admin_types::LogMask` resolves through the glob re-exports).
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use base64::Engine as _;

// ---------------------------------------------------------------------------
// LogKind / LogMask (admin_types root package)
// ---------------------------------------------------------------------------

/// LogMask is a bit mask of log kinds, used to filter console log subscriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogMask(pub u64);

// madmin-go api-log.go: LogMaskSrv = 1 << iota, then one bit per level, LogMaskAll = (1 << iota) - 1 (iota = 7
// there).
pub const LOG_MASK_SRV: LogMask = LogMask(1 << 0); // Deprecated Jan 2024
pub const LOG_MASK_APPLICATION: LogMask = LogMask(1 << 1); // Deprecated Jan 2024
pub const LOG_MASK_FATAL: LogMask = LogMask(1 << 2);
pub const LOG_MASK_WARNING: LogMask = LogMask(1 << 3);
pub const LOG_MASK_ERROR: LogMask = LogMask(1 << 4);
pub const LOG_MASK_EVENT: LogMask = LogMask(1 << 5);
pub const LOG_MASK_INFO: LogMask = LogMask(1 << 6);
pub const LOG_MASK_ALL: LogMask = LogMask((1 << 7) - 1);

impl LogMask {
    /// Contains returns whether all bits in `other` are present in m.
    pub fn includes(&self, other: LogMask) -> bool {
        self.0 & other.0 == other.0
    }

    /// Mask returns the mask as uint64.
    pub fn mask(&self) -> u64 {
        self.0
    }

    pub fn string(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        if self.0 & LOG_MASK_SRV.0 != 0 {
            names.push("minio");
        }
        if self.0 & LOG_MASK_APPLICATION.0 != 0 {
            names.push("application");
        }
        let levels = [(LOG_MASK_FATAL, "fatal"), (LOG_MASK_WARNING, "warning"), (LOG_MASK_ERROR, "error")];
        for (mask, n) in levels.into_iter().chain([(LOG_MASK_EVENT, "event"), (LOG_MASK_INFO, "info")]) {
            if self.0 & mask.0 != 0 {
                names.push(n);
            }
        }
        names.join(",")
    }
}

impl std::fmt::Display for LogMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// Go compares `logKind == 0` against an untyped constant.
impl PartialEq<i32> for LogMask {
    fn eq(&self, other: &i32) -> bool {
        self.0 == *other as u64
    }
}
impl PartialEq<i64> for LogMask {
    fn eq(&self, other: &i64) -> bool {
        self.0 == *other as u64
    }
}
impl PartialEq<u64> for LogMask {
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

impl crate::internal::pubsub::Maskable for LogMask {
    fn mask(&self) -> u64 {
        self.0
    }
}

/// LogKind specifies the kind of log (server or application) used by the log subscription API.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogKind(pub String);

pub const LOG_KIND_SRV: &str = "MINIO";
pub const LOG_KIND_APPLICATION: &str = "APPLICATION";
pub const LOG_KIND_ALL: &str = "ALL";

// Log levels (kinds of individual log entries).
pub const LOG_KIND_FATAL: &str = "FATAL";
pub const LOG_KIND_WARNING: &str = "WARNING";
pub const LOG_KIND_ERROR: &str = "ERROR";
pub const LOG_KIND_EVENT: &str = "EVENT";
pub const LOG_KIND_INFO: &str = "INFO";

impl LogKind {
    /// LogMask returns the mask based on the kind; any other kind (also LogKindAll) is LogMaskAll.
    pub fn log_mask(&self) -> LogMask {
        match self.0.as_str() {
            LOG_KIND_SRV => LOG_MASK_SRV,
            LOG_KIND_APPLICATION => LOG_MASK_APPLICATION,
            LOG_KIND_FATAL => LOG_MASK_FATAL,
            LOG_KIND_WARNING => LOG_MASK_WARNING,
            LOG_KIND_ERROR => LOG_MASK_ERROR,
            LOG_KIND_EVENT => LOG_MASK_EVENT,
            LOG_KIND_INFO => LOG_MASK_INFO,
            _ => LOG_MASK_ALL,
        }
    }

    pub fn string(&self) -> String {
        self.0.clone()
    }
}

impl From<String> for LogKind {
    fn from(text: String) -> Self {
        LogKind(text)
    }
}
impl From<&str> for LogKind {
    fn from(text: &str) -> Self {
        LogKind(text.to_string())
    }
}

// ---------------------------------------------------------------------------
// logger/log
// ---------------------------------------------------------------------------

pub mod log {
    use crate::logger::{LogKind, LogMask};
use s3lite_time::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
    
    

    /// ObjectVersion object version key/versionId
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ObjectVersion {
        #[serde(rename = "objectName")]
        pub object_name: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub version_id: String,
    }

    /// Args - defines the arguments for the API.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Args {
        #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
        pub bucket: String,
        #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
        pub object: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub version_id: String,
        #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
        pub objects: Vec<ObjectVersion>,
    }

    /// Trace - defines the trace.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Trace {
        #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
        pub message: String,
        #[serde(rename = "source", skip_serializing_if = "Vec::is_empty")]
        pub source: Vec<String>,
        #[serde(rename = "variables", skip_serializing_if = "HashMap::is_empty")]
        pub variables: HashMap<String, serde_json::Value>,
    }

    /// API - defines the api type and its args.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct API {
        #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
        pub name: String,
        #[serde(rename = "args", skip_serializing_if = "Option::is_none")]
        pub args: Option<Args>,
    }

    /// Entry - defines fields and values of each log entry.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Entry {
        #[serde(rename = "site", skip_serializing_if = "String::is_empty")]
        pub site: String,
        #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
        pub deployment_id: String,
        #[serde(rename = "level")]
        pub level: String,
        #[serde(rename = "errKind", skip_serializing_if = "String::is_empty")]
        pub log_kind: String,
        #[serde(rename = "time")]
        pub time: Timestamp,
        #[serde(rename = "api", skip_serializing_if = "Option::is_none")]
        pub api: Option<API>,
        #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
        pub remote_host: String,
        #[serde(rename = "host", skip_serializing_if = "String::is_empty")]
        pub host: String,
        #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
        pub request_host: String,
        #[serde(rename = "requestNode", skip_serializing_if = "String::is_empty")]
        pub request_node: String,
        #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
        pub request_id: String,
        #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
        pub user_agent: String,
        #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
        pub message: String,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        pub trace: Option<Trace>,
    }

    impl Default for Entry {
        fn default() -> Self {
            Entry {
                site: String::new(),
                request_host: String::new(),
                request_node: String::new(),
                deployment_id: String::new(),
                level: String::new(),
                log_kind: String::new(),
                time: Timestamp::default(),
                api: None,
                remote_host: String::new(),
                host: String::new(),
                request_id: String::new(),
                user_agent: String::new(),
                message: String::new(),
                trace: None,
            }
        }
    }

    /// Info holds console log messages
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Info {
        #[serde(flatten)]
        pub entry: Entry,
        #[serde(rename = "ConsoleMsg")]
        pub console_msg: String,
        // no omitempty: `"node":""` is written for a single node deployment
        #[serde(rename = "node")]
        pub node_name: String,
    }

    impl Info {
        /// Mask returns the mask based on the error level.
        pub fn mask(&self) -> u64 {
            LogKind(self.entry.level.clone()).log_mask().mask()
        }

        /// SendLog returns true if log pertains to node specified in args.
        pub fn send_log(&self, node: &str, log_kind: LogMask) -> bool {
            if log_kind.includes(LogKind(self.entry.level.clone()).log_mask()) {
                return node.is_empty() || (self.node_name.eq_ignore_ascii_case(node) && !self.entry.time.is_zero());
            }
            false
        }
    }

    impl crate::internal::pubsub::Maskable for Info {
        fn mask(&self) -> u64 {
            Info::mask(self)
        }
    }
}

// ---------------------------------------------------------------------------
// logger/audit
// ---------------------------------------------------------------------------

pub mod audit {
    use s3lite_time::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
    
    

    /// ObjectVersion object version key/versionId
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ObjectVersion {
        #[serde(rename = "objectName")]
        pub object_name: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub version_id: String,
    }

    /// EntryAPI is the anonymous `API` struct of Entry.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EntryAPI {
        #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
        pub name: String,
        #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
        pub bucket: String,
        #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
        pub object: String,
        #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
        pub objects: Vec<ObjectVersion>,
        #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
        pub status: String,
        #[serde(rename = "statusCode", skip_serializing_if = "is_zero_i32")]
        pub status_code: i32,
        #[serde(rename = "rx")]
        pub input_bytes: i64,
        #[serde(rename = "tx")]
        pub output_bytes: i64,
        #[serde(rename = "txHeaders", skip_serializing_if = "is_zero_i64")]
        pub header_bytes: i64,
        #[serde(rename = "timeToFirstByte", skip_serializing_if = "String::is_empty")]
        pub time_to_first_byte: String,
        #[serde(rename = "timeToFirstByteInNS", skip_serializing_if = "String::is_empty")]
        pub time_to_first_byte_in_ns: String,
        #[serde(rename = "timeToResponse", skip_serializing_if = "String::is_empty")]
        pub time_to_response: String,
        #[serde(rename = "timeToResponseInNS", skip_serializing_if = "String::is_empty")]
        pub time_to_response_in_ns: String,
    }

    fn is_zero_i32(value: &i32) -> bool {
        *value == 0
    }
    fn is_zero_i64(value: &i64) -> bool {
        *value == 0
    }

    /// Entry - audit entry logs.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Entry {
        #[serde(rename = "version")]
        pub version: String,
        #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
        pub deployment_id: String,
        #[serde(rename = "siteName", skip_serializing_if = "String::is_empty")]
        pub site_name: String,
        #[serde(rename = "time")]
        pub time: Timestamp,
        #[serde(rename = "event")]
        pub event: String,
        // Class of audit message - S3, admin ops, bucket management
        #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
        pub type_: String,
        // Trigger: "incoming" / "internal" / ...
        #[serde(rename = "trigger")]
        pub trigger: String,
        #[serde(rename = "api")]
        pub api: EntryAPI,
        #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
        pub remote_host: String,
        #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
        pub request_id: String,
        #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
        pub user_agent: String,
        #[serde(rename = "requestPath", skip_serializing_if = "String::is_empty")]
        pub req_path: String,
        #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
        pub req_host: String,
        #[serde(rename = "requestClaims", skip_serializing_if = "HashMap::is_empty")]
        pub req_claims: HashMap<String, serde_json::Value>,
        #[serde(rename = "requestQuery", skip_serializing_if = "HashMap::is_empty")]
        pub req_query: HashMap<String, String>,
        #[serde(rename = "requestHeader", skip_serializing_if = "HashMap::is_empty")]
        pub req_header: HashMap<String, String>,
        #[serde(rename = "responseHeader", skip_serializing_if = "HashMap::is_empty")]
        pub resp_header: HashMap<String, String>,
        #[serde(rename = "tags", skip_serializing_if = "HashMap::is_empty")]
        pub tags: HashMap<String, serde_json::Value>,
        #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty")]
        pub access_key: String,
        #[serde(rename = "parentUser", skip_serializing_if = "String::is_empty")]
        pub parent_user: String,
        #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
        pub error: String,
    }

    impl Default for Entry {
        fn default() -> Self {
            Entry {
                version: String::new(),
                deployment_id: String::new(),
                site_name: String::new(),
                time: Timestamp::default(),
                event: String::new(),
                type_: String::new(),
                trigger: String::new(),
                api: EntryAPI::default(),
                remote_host: String::new(),
                request_id: String::new(),
                user_agent: String::new(),
                req_path: String::new(),
                req_host: String::new(),
                req_claims: HashMap::new(),
                req_query: HashMap::new(),
                req_header: HashMap::new(),
                resp_header: HashMap::new(),
                tags: HashMap::new(),
                access_key: String::new(),
                parent_user: String::new(),
                error: String::new(),
            }
        }
    }
}
