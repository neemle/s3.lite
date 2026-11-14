#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 `logger` package: `logger/log` (console/server log entries) and `logger/audit`
//! (audit log entries), plus the `LogKind` / `LogMask` helpers from the madmin root package
//! (re-exported from `info.rs` so `madmin::LogMask` resolves through the glob re-exports).
use crate::prelude::*;
use chrono::{DateTime, Utc};

// ---------------------------------------------------------------------------
// LogKind / LogMask (madmin root package)
// ---------------------------------------------------------------------------

/// LogMask is a bit mask of log kinds, used to filter console log subscriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogMask(pub u64);

// madmin-go api-log.go: LogMaskMinIO = 1 << iota, then one bit per level, LogMaskAll = (1 << iota) - 1 (iota = 7
// there).
pub const LogMaskMinIO: LogMask = LogMask(1 << 0); // Deprecated Jan 2024
pub const LogMaskApplication: LogMask = LogMask(1 << 1); // Deprecated Jan 2024
pub const LogMaskFatal: LogMask = LogMask(1 << 2);
pub const LogMaskWarning: LogMask = LogMask(1 << 3);
pub const LogMaskError: LogMask = LogMask(1 << 4);
pub const LogMaskEvent: LogMask = LogMask(1 << 5);
pub const LogMaskInfo: LogMask = LogMask(1 << 6);
pub const LogMaskAll: LogMask = LogMask((1 << 7) - 1);

impl LogMask {
    /// Contains returns whether all bits in `other` are present in m.
    pub fn Contains(&self, other: LogMask) -> bool {
        self.0 & other.0 == other.0
    }

    /// Mask returns the mask as uint64.
    pub fn Mask(&self) -> u64 {
        self.0
    }

    pub fn String(&self) -> String {
        let mut v: Vec<&str> = Vec::new();
        if self.0 & LogMaskMinIO.0 != 0 {
            v.push("minio");
        }
        if self.0 & LogMaskApplication.0 != 0 {
            v.push("application");
        }
        let levels = [(LogMaskFatal, "fatal"), (LogMaskWarning, "warning"), (LogMaskError, "error")];
        for (m, n) in levels.into_iter().chain([(LogMaskEvent, "event"), (LogMaskInfo, "info")]) {
            if self.0 & m.0 != 0 {
                v.push(n);
            }
        }
        v.join(",")
    }
}

impl std::fmt::Display for LogMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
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
    fn Mask(&self) -> u64 {
        self.0
    }
}

/// LogKind specifies the kind of log (server or application) used by the log subscription API.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogKind(pub String);

pub const LogKindMinio: &str = "MINIO";
pub const LogKindApplication: &str = "APPLICATION";
pub const LogKindAll: &str = "ALL";

// Log levels (kinds of individual log entries).
pub const LogKindFatal: &str = "FATAL";
pub const LogKindWarning: &str = "WARNING";
pub const LogKindError: &str = "ERROR";
pub const LogKindEvent: &str = "EVENT";
pub const LogKindInfo: &str = "INFO";

impl LogKind {
    /// LogMask returns the mask based on the kind; any other kind (also LogKindAll) is LogMaskAll.
    pub fn LogMask(&self) -> LogMask {
        match self.0.as_str() {
            LogKindMinio => LogMaskMinIO,
            LogKindApplication => LogMaskApplication,
            LogKindFatal => LogMaskFatal,
            LogKindWarning => LogMaskWarning,
            LogKindError => LogMaskError,
            LogKindEvent => LogMaskEvent,
            LogKindInfo => LogMaskInfo,
            _ => LogMaskAll,
        }
    }

    pub fn String(&self) -> String {
        self.0.clone()
    }
}

impl From<String> for LogKind {
    fn from(s: String) -> Self {
        LogKind(s)
    }
}
impl From<&str> for LogKind {
    fn from(s: &str) -> Self {
        LogKind(s.to_string())
    }
}

// ---------------------------------------------------------------------------
// logger/log
// ---------------------------------------------------------------------------

pub mod log {
    use super::*;
    use crate::prelude::*;
    use chrono::{DateTime, Utc};

    /// ObjectVersion object version key/versionId
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ObjectVersion {
        #[serde(rename = "objectName")]
        pub ObjectName: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub VersionID: String,
    }

    /// Args - defines the arguments for the API.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Args {
        #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
        pub Bucket: String,
        #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
        pub Object: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub VersionID: String,
        #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
        pub Objects: Vec<ObjectVersion>,
    }

    /// Trace - defines the trace.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Trace {
        #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
        pub Message: String,
        #[serde(rename = "source", skip_serializing_if = "Vec::is_empty")]
        pub Source: Vec<String>,
        #[serde(rename = "variables", skip_serializing_if = "HashMap::is_empty")]
        pub Variables: HashMap<String, serde_json::Value>,
    }

    /// API - defines the api type and its args.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct API {
        #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
        pub Name: String,
        #[serde(rename = "args", skip_serializing_if = "Option::is_none")]
        pub Args: Option<Args>,
    }

    /// Entry - defines fields and values of each log entry.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Entry {
        #[serde(rename = "site", skip_serializing_if = "String::is_empty")]
        pub Site: String,
        #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
        pub DeploymentID: String,
        #[serde(rename = "level")]
        pub Level: String,
        #[serde(rename = "errKind", skip_serializing_if = "String::is_empty")]
        pub LogKind: String,
        #[serde(rename = "time")]
        pub Time: crate::domain::kernel::gotime::Time,
        #[serde(rename = "api", skip_serializing_if = "Option::is_none")]
        pub API: Option<API>,
        #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
        pub RemoteHost: String,
        #[serde(rename = "host", skip_serializing_if = "String::is_empty")]
        pub Host: String,
        #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
        pub RequestHost: String,
        #[serde(rename = "requestNode", skip_serializing_if = "String::is_empty")]
        pub RequestNode: String,
        #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
        pub RequestID: String,
        #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
        pub UserAgent: String,
        #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
        pub Message: String,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        pub Trace: Option<Trace>,
    }

    impl Default for Entry {
        fn default() -> Self {
            Entry {
                Site: String::new(),
                RequestHost: String::new(),
                RequestNode: String::new(),
                DeploymentID: String::new(),
                Level: String::new(),
                LogKind: String::new(),
                Time: crate::domain::kernel::gotime::Time::default(),
                API: None,
                RemoteHost: String::new(),
                Host: String::new(),
                RequestID: String::new(),
                UserAgent: String::new(),
                Message: String::new(),
                Trace: None,
            }
        }
    }

    /// Info holds console log messages
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Info {
        #[serde(flatten)]
        pub Entry: Entry,
        #[serde(rename = "ConsoleMsg")]
        pub ConsoleMsg: String,
        // no omitempty: `"node":""` is written for a single node deployment
        #[serde(rename = "node")]
        pub NodeName: String,
    }

    impl Info {
        /// Mask returns the mask based on the error level.
        pub fn Mask(&self) -> u64 {
            LogKind(self.Entry.Level.clone()).LogMask().Mask()
        }

        /// SendLog returns true if log pertains to node specified in args.
        pub fn SendLog(&self, node: &str, logKind: LogMask) -> bool {
            if logKind.Contains(LogKind(self.Entry.Level.clone()).LogMask()) {
                return node.is_empty() || (self.NodeName.eq_ignore_ascii_case(node) && !self.Entry.Time.IsZero());
            }
            false
        }
    }

    impl crate::internal::pubsub::Maskable for Info {
        fn Mask(&self) -> u64 {
            Info::Mask(self)
        }
    }
}

// ---------------------------------------------------------------------------
// logger/audit
// ---------------------------------------------------------------------------

pub mod audit {
    use super::*;
    use crate::prelude::*;
    use chrono::{DateTime, Utc};

    /// ObjectVersion object version key/versionId
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ObjectVersion {
        #[serde(rename = "objectName")]
        pub ObjectName: String,
        #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
        pub VersionID: String,
    }

    /// EntryAPI is the anonymous `API` struct of Entry.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EntryAPI {
        #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
        pub Name: String,
        #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
        pub Bucket: String,
        #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
        pub Object: String,
        #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
        pub Objects: Vec<ObjectVersion>,
        #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
        pub Status: String,
        #[serde(rename = "statusCode", skip_serializing_if = "is_zero_i32")]
        pub StatusCode: i32,
        #[serde(rename = "rx")]
        pub InputBytes: i64,
        #[serde(rename = "tx")]
        pub OutputBytes: i64,
        #[serde(rename = "txHeaders", skip_serializing_if = "is_zero_i64")]
        pub HeaderBytes: i64,
        #[serde(rename = "timeToFirstByte", skip_serializing_if = "String::is_empty")]
        pub TimeToFirstByte: String,
        #[serde(rename = "timeToFirstByteInNS", skip_serializing_if = "String::is_empty")]
        pub TimeToFirstByteInNS: String,
        #[serde(rename = "timeToResponse", skip_serializing_if = "String::is_empty")]
        pub TimeToResponse: String,
        #[serde(rename = "timeToResponseInNS", skip_serializing_if = "String::is_empty")]
        pub TimeToResponseInNS: String,
    }

    fn is_zero_i32(v: &i32) -> bool {
        *v == 0
    }
    fn is_zero_i64(v: &i64) -> bool {
        *v == 0
    }

    /// Entry - audit entry logs.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Entry {
        #[serde(rename = "version")]
        pub Version: String,
        #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
        pub DeploymentID: String,
        #[serde(rename = "siteName", skip_serializing_if = "String::is_empty")]
        pub SiteName: String,
        #[serde(rename = "time")]
        pub Time: crate::domain::kernel::gotime::Time,
        #[serde(rename = "event")]
        pub Event: String,
        // Class of audit message - S3, admin ops, bucket management
        #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
        pub Type: String,
        // Trigger: "incoming" / "internal" / ...
        #[serde(rename = "trigger")]
        pub Trigger: String,
        #[serde(rename = "api")]
        pub API: EntryAPI,
        #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
        pub RemoteHost: String,
        #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
        pub RequestID: String,
        #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
        pub UserAgent: String,
        #[serde(rename = "requestPath", skip_serializing_if = "String::is_empty")]
        pub ReqPath: String,
        #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
        pub ReqHost: String,
        #[serde(rename = "requestClaims", skip_serializing_if = "HashMap::is_empty")]
        pub ReqClaims: HashMap<String, serde_json::Value>,
        #[serde(rename = "requestQuery", skip_serializing_if = "HashMap::is_empty")]
        pub ReqQuery: HashMap<String, String>,
        #[serde(rename = "requestHeader", skip_serializing_if = "HashMap::is_empty")]
        pub ReqHeader: HashMap<String, String>,
        #[serde(rename = "responseHeader", skip_serializing_if = "HashMap::is_empty")]
        pub RespHeader: HashMap<String, String>,
        #[serde(rename = "tags", skip_serializing_if = "HashMap::is_empty")]
        pub Tags: HashMap<String, serde_json::Value>,
        #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty")]
        pub AccessKey: String,
        #[serde(rename = "parentUser", skip_serializing_if = "String::is_empty")]
        pub ParentUser: String,
        #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
        pub Error: String,
    }

    impl Default for Entry {
        fn default() -> Self {
            Entry {
                Version: String::new(),
                DeploymentID: String::new(),
                SiteName: String::new(),
                Time: crate::domain::kernel::gotime::Time::default(),
                Event: String::new(),
                Type: String::new(),
                Trigger: String::new(),
                API: EntryAPI::default(),
                RemoteHost: String::new(),
                RequestID: String::new(),
                UserAgent: String::new(),
                ReqPath: String::new(),
                ReqHost: String::new(),
                ReqClaims: HashMap::new(),
                ReqQuery: HashMap::new(),
                ReqHeader: HashMap::new(),
                RespHeader: HashMap::new(),
                Tags: HashMap::new(),
                AccessKey: String::new(),
                ParentUser: String::new(),
                Error: String::new(),
            }
        }
    }
}
