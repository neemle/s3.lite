//! madmin-go shim: trace.go (TraceType bitmask, TraceInfo and friends)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use crate::internal::pubsub::Maskable;

// serde helper: std::time::Duration <-> Go time.Duration (int64 nanoseconds).
pub mod go_duration {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
        (duration.as_nanos() as i64).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        let n = i64::deserialize(deserializer)?;
        Ok(Duration::from_nanos(if n < 0 { 0 } else { n as u64 }))
    }
}

// serde helper: Go []byte <-> standard base64 string (`null` is the nil slice).
pub(crate) mod go_bytes {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            None => Ok(Vec::new()),
            Some(text) => base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).map_err(serde::de::Error::custom),
        }
    }
}

// serde helper: Go `http.Header` (name to values, canonical keys, sorted) <-> `http::HeaderMap`.
pub(crate) mod go_headers {
    use http::{HeaderMap, HeaderName, HeaderValue};
    use s3lite_kernel::domain::kernel::headerkey::canonical_mime_key;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::{BTreeMap, HashMap};

    pub fn serialize<S: Serializer>(headers: &HeaderMap, serializer: S) -> Result<S::Ok, S::Error> {
        let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in headers.keys() {
            let values = headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
            grouped.entry(canonical_mime_key(name.as_str())).or_default().extend(values);
        }
        serializer.collect_map(grouped)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HeaderMap, D::Error> {
        let raw = Option::<HashMap<String, Option<Vec<String>>>>::deserialize(deserializer)?.unwrap_or_default();
        let mut headers = HeaderMap::new();
        for (name, values) in raw {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(serde::de::Error::custom)?;
            for value in values.unwrap_or_default() {
                headers.append(name.clone(), HeaderValue::from_bytes(value.as_bytes()).map_err(serde::de::Error::custom)?);
            }
        }
        Ok(headers)
    }
}

// serde helper: encoding/json writes map keys sorted.
pub mod sorted_map {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::HashMap;

    pub fn serialize<S: Serializer>(map: &HashMap<String, String>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HashMap<String, String>, D::Error> {
        Ok(Option::<HashMap<String, String>>::deserialize(deserializer)?.unwrap_or_default())
    }
}

// TraceType indicates the type of the tracing Info
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TraceType(pub u64);

// TraceOS tracing (OS Calls)
pub const TRACE_OS: TraceType = TraceType(1 << 0);
// TraceStorage tracing (Network /storage calls)
pub const TRACE_STORAGE: TraceType = TraceType(1 << 1);
// TraceS3 provides tracing of S3 API calls
pub const TRACE_S3: TraceType = TraceType(1 << 2);
// TraceInternal tracing internal (.minio.sys/...) HTTP calls
pub const TRACE_INTERNAL: TraceType = TraceType(1 << 3);
// TraceScanner will trace scan operations.
pub const TRACE_SCANNER: TraceType = TraceType(1 << 4);
// TraceDecommission will trace decommission operations.
pub const TRACE_DECOMMISSION: TraceType = TraceType(1 << 5);
// TraceHealing will trace healing operations.
pub const TRACE_HEALING: TraceType = TraceType(1 << 6);
// TraceBatchReplication will trace batch replication operations.
pub const TRACE_BATCH_REPLICATION: TraceType = TraceType(1 << 7);
// TraceBatchKeyRotation will trace batch keyrotation operations.
pub const TRACE_BATCH_KEY_ROTATION: TraceType = TraceType(1 << 8);
// TraceBatchExpire will trace batch expiration operations.
pub const TRACE_BATCH_EXPIRE: TraceType = TraceType(1 << 9);
// TraceRebalance will trace rebalance operations
pub const TRACE_REBALANCE: TraceType = TraceType(1 << 10);
// TraceReplicationResync will trace replication resync operations.
pub const TRACE_REPLICATION_RESYNC: TraceType = TraceType(1 << 11);
// TraceBootstrap will trace bootstrap operations.
pub const TRACE_BOOTSTRAP: TraceType = TraceType(1 << 12);
// Bit 13 was TraceFTP (FTP access calls); the FTP server is gone, the bit stays reserved so the other bits keep their wire values.
// TraceILM will trace ILM operations.
pub const TRACE_ILM: TraceType = TraceType(1 << 14);
// TraceKMS will trace KMS operations.
pub const TRACE_KMS: TraceType = TraceType(1 << 15);

// traceMax is the first unused bit.
const TRACE_MAX: TraceType = TraceType(1 << 16);

// TraceBatch traces all batch operations.
pub const TRACE_BATCH: TraceType = TraceType(TRACE_BATCH_REPLICATION.0 | TRACE_BATCH_KEY_ROTATION.0 | TRACE_BATCH_EXPIRE.0);

// TraceAll contains all valid trace modes (including the reserved bit 13, as on the wire).
// This *may* change as new types are added.
pub const TRACE_ALL: TraceType = TraceType(TRACE_MAX.0 - 1);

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
    fn mask(&self) -> u64 {
        self.0
    }
}

impl TraceType {
    // Contains returns whether all flags in other is present in t.
    pub fn includes(&self, other: TraceType) -> bool {
        self.0 & other.0 == other.0
    }

    // Overlaps returns whether any flags in t overlaps with other.
    pub fn overlaps(&self, other: TraceType) -> bool {
        self.0 & other.0 != 0
    }

    // SingleType returns whether t has a single type set.
    pub fn single_type(&self) -> bool {
        self.0.count_ones() == 1
    }

    // FromUint64 will set a mask to the uint64 value.
    pub fn from_uint64(&mut self, bits: u64) {
        self.0 = bits;
    }

    // Merge will merge other into t.
    pub fn merge(&mut self, other: TraceType) {
        self.0 |= other.0;
    }

    // SetIf will add other if b is true.
    pub fn set_if(&mut self, condition: bool, other: TraceType) {
        if condition {
            self.0 |= other.0;
        }
    }

    // Mask returns the trace type as uint64.
    pub fn mask(&self) -> u64 {
        self.0
    }

    // String returns the name of a single trace type.
    pub fn string(&self) -> String {
        match *self {
            TRACE_OS => "os",
            TRACE_STORAGE => "storage",
            TRACE_S3 => "s3",
            TRACE_INTERNAL => "internal",
            TRACE_SCANNER => "scanner",
            TRACE_DECOMMISSION => "decommission",
            TRACE_HEALING => "healing",
            TRACE_BATCH_REPLICATION => "batch-replication",
            TRACE_BATCH_KEY_ROTATION => "batch-keyrotation",
            TRACE_BATCH_EXPIRE => "batch-expire",
            TRACE_REBALANCE => "rebalance",
            TRACE_REPLICATION_RESYNC => "replication-resync",
            TRACE_BOOTSTRAP => "bootstrap",
            TRACE_ILM => "ilm",
            TRACE_KMS => "kms",
            _ => "",
        }
        .to_string()
    }
}

impl std::fmt::Display for TraceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// TraceInfo - represents a trace record, additionally
// also reports errors if any while listening on trace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceInfo {
    #[serde(rename = "type", default)]
    pub trace_type: TraceType,

    #[serde(rename = "nodename", default)]
    pub node_name: String,
    #[serde(rename = "funcname", default)]
    pub func_name: String,
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "path", default)]
    pub path: String,
    #[serde(rename = "dur", default, with = "go_duration")]
    pub duration: std::time::Duration,

    #[serde(rename = "bytes", default, skip_serializing_if = "is_zero_i64")]
    pub bytes: i64,
    #[serde(rename = "msg", default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(rename = "custom", default, skip_serializing_if = "HashMap::is_empty", with = "sorted_map")]
    pub custom: HashMap<String, String>,

    #[serde(rename = "http", default, skip_serializing_if = "Option::is_none")]
    pub http: Option<TraceHTTPStats>,
    #[serde(rename = "healResult", default, skip_serializing_if = "Option::is_none")]
    pub heal_result: Option<super::HealResultItem>,
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

impl Maskable for TraceInfo {
    // Mask returns the trace type as a mask.
    fn mask(&self) -> u64 {
        self.trace_type.mask()
    }
}

impl TraceInfo {
    // Mask returns the trace type as a mask.
    pub fn mask(&self) -> u64 {
        self.trace_type.mask()
    }
}

// TraceHTTPStats holds statistics for HTTP requests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceHTTPStats {
    #[serde(rename = "request", default)]
    pub req_info: TraceRequestInfo,
    #[serde(rename = "response", default)]
    pub resp_info: TraceResponseInfo,
    #[serde(rename = "stats", default)]
    pub call_stats: TraceCallStats,
}

// TraceCallStats records request stats
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceCallStats {
    #[serde(rename = "inputbytes", default)]
    pub input_bytes: isize,
    #[serde(rename = "outputbytes", default)]
    pub output_bytes: isize,
    #[serde(rename = "latency", default, with = "go_duration")]
    pub latency: std::time::Duration,
    #[serde(rename = "timetofirstbyte", default, with = "go_duration")]
    pub time_to_first_byte: std::time::Duration,
}

// TraceRequestInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceRequestInfo {
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "proto", default)]
    pub proto: String,
    #[serde(rename = "method", default)]
    pub method: String,
    #[serde(rename = "path", default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(rename = "rawquery", default, skip_serializing_if = "String::is_empty")]
    pub raw_query: String,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub body: Vec<u8>,
    #[serde(rename = "client", default)]
    pub client: String,
}

// TraceResponseInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceResponseInfo {
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub body: Vec<u8>,
    #[serde(rename = "statuscode", default, skip_serializing_if = "is_zero_i32")]
    pub status_code: i32,
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

// ServiceTraceOpts holds tracing options
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServiceTraceOpts {
    // Trace types:
    #[serde(rename = "S3")]
    pub s3: bool,
    #[serde(rename = "Internal")]
    pub internal: bool,
    #[serde(rename = "Storage")]
    pub storage: bool,
    #[serde(rename = "OS")]
    pub os: bool,
    #[serde(rename = "Scanner")]
    pub scanner: bool,
    #[serde(rename = "Decommission")]
    pub decommission: bool,
    #[serde(rename = "Healing")]
    pub healing: bool,
    #[serde(rename = "BatchReplication")]
    pub batch_replication: bool,
    #[serde(rename = "BatchKeyRotation")]
    pub batch_key_rotation: bool,
    #[serde(rename = "BatchExpire")]
    pub batch_expire: bool,
    #[serde(rename = "Rebalance")]
    pub rebalance: bool,
    #[serde(rename = "ReplicationResync")]
    pub replication_resync: bool,
    #[serde(rename = "Bootstrap")]
    pub bootstrap: bool,
    #[serde(rename = "ILM")]
    pub ilm: bool,
    #[serde(rename = "KMS")]
    pub kms: bool,

    // Filter options
    #[serde(rename = "OnlyErrors")]
    pub only_errors: bool,
    #[serde(rename = "Threshold")]
    #[serde(with = "go_duration")]
    pub threshold: std::time::Duration,
}

impl ServiceTraceOpts {
    // TraceTypes returns the trace types.
    pub fn trace_types(&self) -> TraceType {
        let mut trace_type = TraceType::default();
        trace_type.set_if(self.s3, TRACE_S3);
        trace_type.set_if(self.internal, TRACE_INTERNAL);
        trace_type.set_if(self.storage, TRACE_STORAGE);
        trace_type.set_if(self.os, TRACE_OS);
        trace_type.set_if(self.scanner, TRACE_SCANNER);
        trace_type.set_if(self.decommission, TRACE_DECOMMISSION);
        trace_type.set_if(self.healing, TRACE_HEALING);
        trace_type.set_if(self.batch_replication, TRACE_BATCH_REPLICATION);
        trace_type.set_if(self.batch_key_rotation, TRACE_BATCH_KEY_ROTATION);
        trace_type.set_if(self.batch_expire, TRACE_BATCH_EXPIRE);
        trace_type.set_if(self.rebalance, TRACE_REBALANCE);
        trace_type.set_if(self.replication_resync, TRACE_REPLICATION_RESYNC);
        trace_type.set_if(self.bootstrap, TRACE_BOOTSTRAP);
        trace_type.set_if(self.ilm, TRACE_ILM);
        trace_type.set_if(self.kms, TRACE_KMS);
        trace_type
    }

    // AddParams will add parameters to a URL.
    pub fn add_params(&self, values: &mut s3lite_urlkit::Values) {
        values.set("err", &self.only_errors.to_string());
        values.set("s3", &self.s3.to_string());
        values.set("internal", &self.internal.to_string());
        values.set("storage", &self.storage.to_string());
        values.set("os", &self.os.to_string());
        values.set("scanner", &self.scanner.to_string());
        values.set("decom", &self.decommission.to_string());
        values.set("healing", &self.healing.to_string());
        values.set("batch-replication", &self.batch_replication.to_string());
        values.set("batch-keyrotation", &self.batch_key_rotation.to_string());
        values.set("batch-expire", &self.batch_expire.to_string());
        values.set("rebalance", &self.rebalance.to_string());
        values.set("replication-resync", &self.replication_resync.to_string());
        values.set("bootstrap", &self.bootstrap.to_string());
        values.set("ilm", &self.ilm.to_string());
        values.set("kms", &self.kms.to_string());
        if self.threshold > std::time::Duration::ZERO {
            values.set("threshold", &format!("{}ns", self.threshold.as_nanos()));
        }
    }

    // ParseParams will parse parameters from the form values of a request.
    pub fn parse_params(&mut self, form: &s3lite_urlkit::Values) -> Result<()> {
        self.parse_form(&|key: &str| form.get_value(key))
    }

    // ParseForm parses the parameters with the lookup of a query value ("" when absent).
    pub fn parse_form(&mut self, form: &dyn Fn(&str) -> String) -> Result<()> {
        self.s3 = form("s3") == "true";
        self.os = form("os") == "true";
        self.scanner = form("scanner") == "true";
        self.decommission = form("decom") == "true";
        self.healing = form("healing") == "true";
        self.batch_replication = form("batch-replication") == "true";
        self.batch_key_rotation = form("batch-keyrotation") == "true";
        self.batch_expire = form("batch-expire") == "true";
        self.rebalance = form("rebalance") == "true";
        self.storage = form("storage") == "true";
        self.internal = form("internal") == "true";
        self.only_errors = form("err") == "true";
        self.replication_resync = form("replication-resync") == "true";
        self.bootstrap = form("bootstrap") == "true";
        self.ilm = form("ilm") == "true";
        self.kms = form("kms") == "true";

        let th = form("threshold");
        if th != "" {
            self.threshold = s3lite_time::parse_signed_duration(&th)?.to_std();
        }
        Ok(())
    }
}
