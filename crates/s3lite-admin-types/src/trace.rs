//! madmin-go shim: trace.go (TraceType bitmask, TraceInfo and friends)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use crate::internal::pubsub::Maskable;

// serde helper: std::time::Duration <-> Go time.Duration (int64 nanoseconds).
pub mod go_duration {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        (d.as_nanos() as i64).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        let n = i64::deserialize(d)?;
        Ok(Duration::from_nanos(if n < 0 { 0 } else { n as u64 }))
    }
}

// serde helper: Go []byte <-> standard base64 string (`null` is the nil slice).
pub mod go_bytes {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        match Option::<String>::deserialize(d)? {
            None => Ok(Vec::new()),
            Some(s) => base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom),
        }
    }
}

// serde helper: Go `http.Header` (name to values, canonical keys, sorted) <-> `http::HeaderMap`.
pub mod go_headers {
    use http::{HeaderMap, HeaderName, HeaderValue};
    use s3lite_kernel::domain::kernel::headerkey::canonical_mime_key;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::{BTreeMap, HashMap};

    pub fn serialize<S: Serializer>(h: &HeaderMap, s: S) -> Result<S::Ok, S::Error> {
        let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in h.keys() {
            let values = h.get_all(name).iter().map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
            m.entry(canonical_mime_key(name.as_str())).or_default().extend(values);
        }
        s.collect_map(m)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HeaderMap, D::Error> {
        let m = Option::<HashMap<String, Option<Vec<String>>>>::deserialize(d)?.unwrap_or_default();
        let mut h = HeaderMap::new();
        for (name, values) in m {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(serde::de::Error::custom)?;
            for v in values.unwrap_or_default() {
                h.append(name.clone(), HeaderValue::from_bytes(v.as_bytes()).map_err(serde::de::Error::custom)?);
            }
        }
        Ok(h)
    }
}

// serde helper: encoding/json writes map keys sorted.
pub mod sorted_map {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::HashMap;

    pub fn serialize<S: Serializer>(m: &HashMap<String, String>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(m.iter().collect::<std::collections::BTreeMap<_, _>>())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<String, String>, D::Error> {
        Ok(Option::<HashMap<String, String>>::deserialize(d)?.unwrap_or_default())
    }
}

// TraceType indicates the type of the tracing Info
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TraceType(pub u64);

// TraceOS tracing (OS Calls)
pub const TraceOS: TraceType = TraceType(1 << 0);
// TraceStorage tracing (Network /storage calls)
pub const TraceStorage: TraceType = TraceType(1 << 1);
// TraceS3 provides tracing of S3 API calls
pub const TraceS3: TraceType = TraceType(1 << 2);
// TraceInternal tracing internal (.minio.sys/...) HTTP calls
pub const TraceInternal: TraceType = TraceType(1 << 3);
// TraceScanner will trace scan operations.
pub const TraceScanner: TraceType = TraceType(1 << 4);
// TraceDecommission will trace decommission operations.
pub const TraceDecommission: TraceType = TraceType(1 << 5);
// TraceHealing will trace healing operations.
pub const TraceHealing: TraceType = TraceType(1 << 6);
// TraceBatchReplication will trace batch replication operations.
pub const TraceBatchReplication: TraceType = TraceType(1 << 7);
// TraceBatchKeyRotation will trace batch keyrotation operations.
pub const TraceBatchKeyRotation: TraceType = TraceType(1 << 8);
// TraceBatchExpire will trace batch expiration operations.
pub const TraceBatchExpire: TraceType = TraceType(1 << 9);
// TraceRebalance will trace rebalance operations
pub const TraceRebalance: TraceType = TraceType(1 << 10);
// TraceReplicationResync will trace replication resync operations.
pub const TraceReplicationResync: TraceType = TraceType(1 << 11);
// TraceBootstrap will trace bootstrap operations.
pub const TraceBootstrap: TraceType = TraceType(1 << 12);
// TraceFTP will trace ftp access calls.
pub const TraceFTP: TraceType = TraceType(1 << 13);
// TraceILM will trace ILM operations.
pub const TraceILM: TraceType = TraceType(1 << 14);
// TraceKMS will trace KMS operations.
pub const TraceKMS: TraceType = TraceType(1 << 15);

// traceMax is the first unused bit.
const traceMax: TraceType = TraceType(1 << 16);

// TraceBatch traces all batch operations.
pub const TraceBatch: TraceType = TraceType(TraceBatchReplication.0 | TraceBatchKeyRotation.0 | TraceBatchExpire.0);

// TraceAll contains all valid trace modes.
// This *may* change as new types are added.
pub const TraceAll: TraceType = TraceType(traceMax.0 - 1);

impl std::ops::BitOr for TraceType {
    type Output = TraceType;
    fn bitor(self, rhs: TraceType) -> TraceType {
        TraceType(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for TraceType {
    type Output = TraceType;
    fn bitand(self, rhs: TraceType) -> TraceType {
        TraceType(self.0 & rhs.0)
    }
}

impl std::ops::BitOrAssign for TraceType {
    fn bitor_assign(&mut self, rhs: TraceType) {
        self.0 |= rhs.0;
    }
}

impl std::ops::Not for TraceType {
    type Output = TraceType;
    fn not(self) -> TraceType {
        TraceType(!self.0)
    }
}

impl Maskable for TraceType {
    fn Mask(&self) -> u64 {
        self.0
    }
}

impl TraceType {
    // Contains returns whether all flags in other is present in t.
    pub fn Contains(&self, other: TraceType) -> bool {
        self.0 & other.0 == other.0
    }

    // Overlaps returns whether any flags in t overlaps with other.
    pub fn Overlaps(&self, other: TraceType) -> bool {
        self.0 & other.0 != 0
    }

    // SingleType returns whether t has a single type set.
    pub fn SingleType(&self) -> bool {
        self.0.count_ones() == 1
    }

    // FromUint64 will set a mask to the uint64 value.
    pub fn FromUint64(&mut self, m: u64) {
        self.0 = m;
    }

    // Merge will merge other into t.
    pub fn Merge(&mut self, other: TraceType) {
        self.0 |= other.0;
    }

    // SetIf will add other if b is true.
    pub fn SetIf(&mut self, b: bool, other: TraceType) {
        if b {
            self.0 |= other.0;
        }
    }

    // Mask returns the trace type as uint64.
    pub fn Mask(&self) -> u64 {
        self.0
    }

    // String returns the name of a single trace type.
    pub fn String(&self) -> String {
        match *self {
            TraceOS => "os",
            TraceStorage => "storage",
            TraceS3 => "s3",
            TraceInternal => "internal",
            TraceScanner => "scanner",
            TraceDecommission => "decommission",
            TraceHealing => "healing",
            TraceBatchReplication => "batch-replication",
            TraceBatchKeyRotation => "batch-keyrotation",
            TraceBatchExpire => "batch-expire",
            TraceRebalance => "rebalance",
            TraceReplicationResync => "replication-resync",
            TraceBootstrap => "bootstrap",
            TraceFTP => "ftp",
            TraceILM => "ilm",
            TraceKMS => "kms",
            _ => "",
        }
        .to_string()
    }
}

impl std::fmt::Display for TraceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// TraceInfo - represents a trace record, additionally
// also reports errors if any while listening on trace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceInfo {
    #[serde(rename = "type", default)]
    pub TraceType: TraceType,

    #[serde(rename = "nodename", default)]
    pub NodeName: String,
    #[serde(rename = "funcname", default)]
    pub FuncName: String,
    #[serde(rename = "time", default)]
    pub Time: Timestamp,
    #[serde(rename = "path", default)]
    pub Path: String,
    #[serde(rename = "dur", default, with = "go_duration")]
    pub Duration: std::time::Duration,

    #[serde(rename = "bytes", default, skip_serializing_if = "is_zero_i64")]
    pub Bytes: i64,
    #[serde(rename = "msg", default, skip_serializing_if = "String::is_empty")]
    pub Message: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub Error: String,
    #[serde(rename = "custom", default, skip_serializing_if = "HashMap::is_empty", with = "sorted_map")]
    pub Custom: HashMap<String, String>,

    #[serde(rename = "http", default, skip_serializing_if = "Option::is_none")]
    pub HTTP: Option<TraceHTTPStats>,
    #[serde(rename = "healResult", default, skip_serializing_if = "Option::is_none")]
    pub HealResult: Option<super::HealResultItem>,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

impl Maskable for TraceInfo {
    // Mask returns the trace type as a mask.
    fn Mask(&self) -> u64 {
        self.TraceType.Mask()
    }
}

impl TraceInfo {
    // Mask returns the trace type as a mask.
    pub fn Mask(&self) -> u64 {
        self.TraceType.Mask()
    }
}

// TraceHTTPStats holds statistics for HTTP requests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceHTTPStats {
    #[serde(rename = "request", default)]
    pub ReqInfo: TraceRequestInfo,
    #[serde(rename = "response", default)]
    pub RespInfo: TraceResponseInfo,
    #[serde(rename = "stats", default)]
    pub CallStats: TraceCallStats,
}

// TraceCallStats records request stats
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceCallStats {
    #[serde(rename = "inputbytes", default)]
    pub InputBytes: isize,
    #[serde(rename = "outputbytes", default)]
    pub OutputBytes: isize,
    #[serde(rename = "latency", default, with = "go_duration")]
    pub Latency: std::time::Duration,
    #[serde(rename = "timetofirstbyte", default, with = "go_duration")]
    pub TimeToFirstByte: std::time::Duration,
}

// TraceRequestInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceRequestInfo {
    #[serde(rename = "time", default)]
    pub Time: Timestamp,
    #[serde(rename = "proto", default)]
    pub Proto: String,
    #[serde(rename = "method", default)]
    pub Method: String,
    #[serde(rename = "path", default, skip_serializing_if = "String::is_empty")]
    pub Path: String,
    #[serde(rename = "rawquery", default, skip_serializing_if = "String::is_empty")]
    pub RawQuery: String,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub Headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub Body: Vec<u8>,
    #[serde(rename = "client", default)]
    pub Client: String,
}

// TraceResponseInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceResponseInfo {
    #[serde(rename = "time", default)]
    pub Time: Timestamp,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub Headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub Body: Vec<u8>,
    #[serde(rename = "statuscode", default, skip_serializing_if = "is_zero_i32")]
    pub StatusCode: i32,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

// ServiceTraceOpts holds tracing options
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServiceTraceOpts {
    // Trace types:
    pub S3: bool,
    pub Internal: bool,
    pub Storage: bool,
    pub OS: bool,
    pub Scanner: bool,
    pub Decommission: bool,
    pub Healing: bool,
    pub BatchReplication: bool,
    pub BatchKeyRotation: bool,
    pub BatchExpire: bool,
    pub Rebalance: bool,
    pub ReplicationResync: bool,
    pub Bootstrap: bool,
    pub FTP: bool,
    pub ILM: bool,
    pub KMS: bool,

    // Filter options
    pub OnlyErrors: bool,
    #[serde(with = "go_duration")]
    pub Threshold: std::time::Duration,
}

impl ServiceTraceOpts {
    // TraceTypes returns the trace types.
    pub fn TraceTypes(&self) -> TraceType {
        let mut t = TraceType::default();
        t.SetIf(self.S3, TraceS3);
        t.SetIf(self.Internal, TraceInternal);
        t.SetIf(self.Storage, TraceStorage);
        t.SetIf(self.OS, TraceOS);
        t.SetIf(self.Scanner, TraceScanner);
        t.SetIf(self.Decommission, TraceDecommission);
        t.SetIf(self.Healing, TraceHealing);
        t.SetIf(self.BatchReplication, TraceBatchReplication);
        t.SetIf(self.BatchKeyRotation, TraceBatchKeyRotation);
        t.SetIf(self.BatchExpire, TraceBatchExpire);
        t.SetIf(self.Rebalance, TraceRebalance);
        t.SetIf(self.ReplicationResync, TraceReplicationResync);
        t.SetIf(self.Bootstrap, TraceBootstrap);
        t.SetIf(self.FTP, TraceFTP);
        t.SetIf(self.ILM, TraceILM);
        t.SetIf(self.KMS, TraceKMS);
        t
    }

    // AddParams will add parameters to a URL.
    pub fn AddParams(&self, u: &mut s3lite_urlkit::Values) {
        u.Set("err", &self.OnlyErrors.to_string());
        u.Set("s3", &self.S3.to_string());
        u.Set("internal", &self.Internal.to_string());
        u.Set("storage", &self.Storage.to_string());
        u.Set("os", &self.OS.to_string());
        u.Set("scanner", &self.Scanner.to_string());
        u.Set("decom", &self.Decommission.to_string());
        u.Set("healing", &self.Healing.to_string());
        u.Set("batch-replication", &self.BatchReplication.to_string());
        u.Set("batch-keyrotation", &self.BatchKeyRotation.to_string());
        u.Set("batch-expire", &self.BatchExpire.to_string());
        u.Set("rebalance", &self.Rebalance.to_string());
        u.Set("replication-resync", &self.ReplicationResync.to_string());
        u.Set("bootstrap", &self.Bootstrap.to_string());
        u.Set("ftp", &self.FTP.to_string());
        u.Set("ilm", &self.ILM.to_string());
        u.Set("kms", &self.KMS.to_string());
        if self.Threshold > std::time::Duration::ZERO {
            u.Set("threshold", &format!("{}ns", self.Threshold.as_nanos()));
        }
    }

    // ParseParams will parse parameters from the form values of a request.
    pub fn ParseParams(&mut self, form: &s3lite_urlkit::Values) -> Result<()> {
        self.ParseForm(&|key: &str| form.Get(key))
    }

    // ParseForm parses the parameters with the lookup of a query value ("" when absent).
    pub fn ParseForm(&mut self, form: &dyn Fn(&str) -> String) -> Result<()> {
        self.S3 = form("s3") == "true";
        self.OS = form("os") == "true";
        self.Scanner = form("scanner") == "true";
        self.Decommission = form("decom") == "true";
        self.Healing = form("healing") == "true";
        self.BatchReplication = form("batch-replication") == "true";
        self.BatchKeyRotation = form("batch-keyrotation") == "true";
        self.BatchExpire = form("batch-expire") == "true";
        self.Rebalance = form("rebalance") == "true";
        self.Storage = form("storage") == "true";
        self.Internal = form("internal") == "true";
        self.OnlyErrors = form("err") == "true";
        self.ReplicationResync = form("replication-resync") == "true";
        self.Bootstrap = form("bootstrap") == "true";
        self.FTP = form("ftp") == "true";
        self.ILM = form("ilm") == "true";
        self.KMS = form("kms") == "true";

        let th = form("threshold");
        if th != "" {
            self.Threshold = s3lite_time::parse_signed_duration(&th)?.to_std();
        }
        Ok(())
    }
}
