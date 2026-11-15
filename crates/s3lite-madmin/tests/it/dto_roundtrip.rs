//! Wire round trips of every serde DTO of the contract: a default value, then a value whose zero leaves were
//! replaced by non-zero ones (found by probing candidate leaves against the type's own deserializer), must survive
//! `value -> T -> value` and `T -> string -> T` unchanged.
use serde::de::{DeserializeOwned, Deserializer, Visitor};
use serde::Serialize;
use serde_json::{json, Value};

const CANDIDATES: [&str; 14] = [
    "{}", "\"x\"", "\"AAAA\"", "1", "true", "[\"x\"]", "[1]", "[{}]", "[true]", "{\"k\":\"x\"}", "{\"k\":1}", "{\"k\":{}}", "{\"k\":true}", "{\"k\":[\"x\"]}",
];

fn is_zero_leaf(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !*b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

fn zero_leaves(v: &Value, ptr: &mut String, out: &mut Vec<String>) {
    match v {
        Value::Object(o) if !o.is_empty() => {
            for (k, c) in o {
                let keep = ptr.len();
                ptr.push('/');
                ptr.push_str(&k.replace('~', "~0").replace('/', "~1"));
                zero_leaves(c, ptr, out);
                ptr.truncate(keep);
            }
        }
        Value::Array(a) if !a.is_empty() => {
            for (i, c) in a.iter().enumerate() {
                let keep = ptr.len();
                ptr.push_str(&format!("/{}", i));
                zero_leaves(c, ptr, out);
                ptr.truncate(keep);
            }
        }
        other if is_zero_leaf(other) => out.push(ptr.clone()),
        _ => {}
    }
}

fn candidates_for(v: &Value) -> Vec<Value> {
    match v {
        Value::Bool(_) => vec![json!(true)],
        Value::Number(n) if n.is_f64() => vec![json!(1.5), json!(1)],
        Value::Number(_) => vec![json!(1)],
        Value::String(_) => vec![json!("x")],
        _ => CANDIDATES.iter().map(|c| serde_json::from_str(c).unwrap()).collect(),
    }
}

fn renormalise<T: Serialize + DeserializeOwned>(root: &Value) -> Option<Value> {
    let t: T = serde_json::from_value(root.clone()).ok()?;
    serde_json::to_value(&t).ok()
}

/// Puts the first candidate the type accepts at `ptr`; a candidate that the type ignores (unknown keys) is no fill.
fn try_fill<T: Serialize + DeserializeOwned>(root: &mut Value, ptr: &str) -> bool {
    let before = root.clone();
    let original = root.pointer(ptr).cloned().unwrap_or(Value::Null);
    for cand in candidates_for(&original) {
        *root.pointer_mut(ptr).unwrap() = cand;
        match renormalise::<T>(root) {
            Some(norm) if norm != before => {
                *root = norm;
                return true;
            }
            Some(_) => {}
            None => {}
        }
    }
    *root = before;
    false
}

/// Captures the field list serde hands to `deserialize_struct` (the wire names, so also those a default value omits).
struct Probe(Vec<&'static str>);

impl<'de> Deserializer<'de> for &mut Probe {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("probe"))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _: &'static str, fields: &'static [&'static str], _: V) -> Result<V::Value, Self::Error> {
        self.0 = fields.to_vec();
        Err(serde::de::Error::custom("probe"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

fn field_names<T: DeserializeOwned>() -> Vec<&'static str> {
    let mut probe = Probe(Vec::new());
    let _ = T::deserialize(&mut probe);
    probe.0
}

/// Adds the keys a struct reads but its default value leaves out (`skip_serializing_if`), so they get filled too.
fn add_omitted_keys<T: Serialize + DeserializeOwned>(root: &mut Value) -> usize {
    let mut added = 0;
    for key in field_names::<T>() {
        let has = root.as_object().map_or(true, |o| o.contains_key(key));
        if has {
            continue;
        }
        let original = root.clone();
        root.as_object_mut().unwrap().insert(key.to_string(), Value::Null);
        let ptr = format!("/{}", key.replace('~', "~0").replace('/', "~1"));
        if try_fill::<T>(root, &ptr) && *root != original {
            added += 1;
        } else {
            *root = original;
        }
    }
    added
}

/// Fills every zero leaf the type accepts a non-zero value for; returns how many leaves were filled.
fn fill<T: Serialize + DeserializeOwned>(root: &mut Value) -> usize {
    let mut filled = add_omitted_keys::<T>(root);
    for _round in 0..5 {
        let mut leaves = Vec::new();
        zero_leaves(root, &mut String::new(), &mut leaves);
        let before = filled;
        for ptr in leaves {
            if root.pointer(&ptr).is_some() && try_fill::<T>(root, &ptr) {
                filled += 1;
            }
        }
        if filled == before {
            break;
        }
    }
    filled
}

fn to_v<T: Serialize>(t: &T) -> Result<Value, String> {
    serde_json::to_value(t).map_err(|e| format!("serialize: {}", e))
}

fn from_v<T: DeserializeOwned>(v: &Value) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("deserialize {}: {}", v, e))
}

/// Round-trips the default and a filled instance of T; returns the number of filled leaves. `dup` copies a value,
/// `same` compares two values (types without `PartialEq` pass `None`).
pub fn check_with<T: Serialize + DeserializeOwned + Default + std::fmt::Debug>(dup: fn(&T) -> T, same: Option<fn(&T, &T) -> bool>) -> Result<usize, String> {
    let def = to_v(&T::default())?;
    if to_v(&from_v::<T>(&def)?)? != def {
        return Err("default value does not round trip".into());
    }
    // a document without any key is the default value (or the type has required fields)
    if let Ok(t) = serde_json::from_str::<T>("{}") {
        if to_v(&t)? != def {
            return Err("{} does not decode to the default value".into());
        }
    }
    // the positional (array) form of a struct whose fields all have defaults is the default value too
    if let Ok(t) = serde_json::from_str::<T>("[]") {
        if to_v(&t)? != def || to_v(&from_v::<T>(&json!([]))?)? != def {
            return Err("[] does not decode to the default value".into());
        }
    }
    let mut filled = def.clone();
    let n = fill::<T>(&mut filled);
    let t: T = from_v(&filled)?;
    let copy = dup(&t);
    if format!("{:?}", copy).is_empty() {
        return Err("empty debug output".into());
    }
    if let Some(same) = same {
        if !same(&t, &copy) || (n > 0 && same(&t, &T::default())) {
            return Err(format!("PartialEq does not see the filled leaves (n={}, filled={}, value={:?})", n, filled, t));
        }
    }
    let out = to_v(&copy)?;
    if out != filled {
        return Err(format!("filled value changed on the wire: {} -> {}", filled, out));
    }
    let text = serde_json::to_string(&t).map_err(|e| e.to_string())?;
    let again: T = serde_json::from_str(&text).map_err(|e| format!("from_str {}: {}", text, e))?;
    if to_v(&again)? != filled {
        return Err("string round trip differs".into());
    }
    positional_form::<T>(&filled)?;
    Ok(n)
}

/// A struct is also readable from an array of its fields (serde derives a sequence form for every struct). Go never
/// sends one, so only decoding must not fail in a way other than an error, and a decoded value must serialize.
fn positional_form<T: Serialize + DeserializeOwned>(filled: &Value) -> Result<(), String> {
    let Some(fields) = filled.as_object() else { return Ok(()) };
    let array = Value::Array(fields.values().cloned().collect());
    for decoded in [serde_json::from_value::<T>(array.clone()), serde_json::from_str::<T>(&array.to_string())] {
        if let Ok(t) = decoded {
            to_v(&t)?;
        }
    }
    Ok(())
}

type Case = (&'static str, fn() -> Result<usize, String>);

fn check_eq<T: Serialize + DeserializeOwned + Default + Clone + PartialEq + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, Some(|a, b| a == b))
}

fn check_plain<T: Serialize + DeserializeOwned + Default + Clone + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, None)
}

macro_rules! all_types {
    (eq: [$($e:ty),* $(,)?], plain: [$($p:ty),* $(,)?]) => {
        fn cases() -> Vec<Case> {
            let mut v: Vec<Case> = vec![$((stringify!($e), check_eq::<$e> as fn() -> Result<usize, String>)),*];
            v.extend([$((stringify!($p), check_plain::<$p> as fn() -> Result<usize, String>)),*]);
            // manual Default implementations
            v.push(("log::Entry", check_eq::<s3lite_madmin::logger::log::Entry> as fn() -> Result<usize, String>));
            v.push(("audit::Entry", check_eq::<s3lite_madmin::logger::audit::Entry> as fn() -> Result<usize, String>));
            v.push(("RPCMetrics", check_plain::<s3lite_madmin::RPCMetrics> as fn() -> Result<usize, String>));
            v.push(("Credentials", check_eq::<s3lite_madmin::Credentials> as fn() -> Result<usize, String>));
            // not Clone: copied through its wire form
            v.push(("DiffInfo", || check_with::<s3lite_madmin::DiffInfo>(|d| serde_json::from_value(serde_json::to_value(d).unwrap()).unwrap(), None)));
            v
        }
    };
}

all_types! {
    eq: [
        s3lite_madmin::AccountAccess,
        s3lite_madmin::ServerUpdateStatus,
        s3lite_madmin::MetaStatus,
        s3lite_madmin::BucketStatus,
        s3lite_madmin::BucketMetaImportErrs,
        s3lite_madmin::BatchJobResult,
        s3lite_madmin::ListBatchJobsResult,
        s3lite_madmin::ARN,
        s3lite_madmin::BucketTarget,
        s3lite_madmin::BucketTargets,
        s3lite_madmin::BucketQuota,
        s3lite_madmin::client::ErrorResponse,
        s3lite_madmin::ConfigHistoryEntry,
        s3lite_madmin::HealScanMode,
        s3lite_madmin::HealOpts,
        s3lite_madmin::HealStartSuccess,
        s3lite_madmin::HealTaskStatus,
        s3lite_madmin::HealItemType,
        s3lite_madmin::HealDriveInfo,
        s3lite_madmin::HealResultDrives,
        s3lite_madmin::HealResultItem,
        s3lite_madmin::HealingDisk,
        s3lite_madmin::SetStatus,
        s3lite_madmin::MRFStatus,
        s3lite_madmin::BgHealState,
        s3lite_madmin::IDPListItem,
        s3lite_madmin::IDPCfgInfo,
        s3lite_madmin::IDPConfig,
        s3lite_madmin::IDPSettings,
        s3lite_madmin::LDAPSettings,
        s3lite_madmin::OpenIDSettings,
        s3lite_madmin::OpenIDProviderSettings,
        s3lite_madmin::Buckets,
        s3lite_madmin::Objects,
        s3lite_madmin::Versions,
        s3lite_madmin::DeleteMarkers,
        s3lite_madmin::Usage,
        s3lite_madmin::Status,
        s3lite_madmin::LDAP,
        s3lite_madmin::Services,
        s3lite_madmin::BackendDisks,
        s3lite_madmin::ErasureBackend,
        s3lite_madmin::BackendInfo,
        s3lite_madmin::StorageInfo,
        s3lite_madmin::TimedAction,
        s3lite_madmin::DiskMetrics,
        s3lite_madmin::Disk,
        s3lite_madmin::ErasureSetInfo,
        s3lite_madmin::MemStats,
        s3lite_madmin::GCStats,
        s3lite_madmin::ServerProperties,
        s3lite_madmin::InfoMessage,
        s3lite_madmin::NodeCommon,
        s3lite_madmin::SysErrors,
        s3lite_madmin::SysService,
        s3lite_madmin::SysServices,
        s3lite_madmin::TimeInfo,
        s3lite_madmin::SysConfig,
        s3lite_madmin::CPU,
        s3lite_madmin::CPUFreqStats,
        s3lite_madmin::CPUs,
        s3lite_madmin::Partition,
        s3lite_madmin::Partitions,
        s3lite_madmin::HostInfoStat,
        s3lite_madmin::TemperatureStat,
        s3lite_madmin::OSInfo,
        s3lite_madmin::MemInfo,
        s3lite_madmin::ProcInfo,
        s3lite_madmin::NetSettings,
        s3lite_madmin::NetInfo,
        s3lite_madmin::KubernetesInfo,
        s3lite_madmin::SysHealthInfo,
        s3lite_madmin::SrvConfig,
        s3lite_madmin::TLSCert,
        s3lite_madmin::TLSInfo,
        s3lite_madmin::ServerInfo,
        s3lite_madmin::ClusterInfo,
        s3lite_madmin::ClusterRegistrationInfo,
        s3lite_madmin::LockEntry,
        s3lite_madmin::LockEntries,
        s3lite_madmin::ProcTimesStat,
        s3lite_madmin::IOCountersStat,
        s3lite_madmin::MemoryInfoStat,
        s3lite_madmin::MemoryMapsStat,
        s3lite_madmin::NumCtxSwitchesStat,
        s3lite_madmin::PageFaultsStat,
        s3lite_madmin::KMSState,
        s3lite_madmin::KMSKeyStatus,
        s3lite_madmin::KMSMetrics,
        s3lite_madmin::KMSLatencyHistogram,
        s3lite_madmin::KMSAPI,
        s3lite_madmin::KMSVersion,
        s3lite_madmin::KMSKeyInfo,
        s3lite_madmin::KMS,
        s3lite_madmin::logger::LogMask,
        s3lite_madmin::logger::LogKind,
        s3lite_madmin::logger::log::ObjectVersion,
        s3lite_madmin::logger::log::Args,
        s3lite_madmin::logger::log::Trace,
        s3lite_madmin::logger::log::API,
        s3lite_madmin::logger::log::Info,
        s3lite_madmin::logger::audit::ObjectVersion,
        s3lite_madmin::logger::audit::EntryAPI,
        s3lite_madmin::MetricType,
        s3lite_madmin::RuntimeMetrics,
        s3lite_madmin::Float64Histogram,
        s3lite_madmin::ScannerMetricsLastMinute,
        s3lite_madmin::ScannerMetrics,
        s3lite_madmin::DiskIOStats,
        s3lite_madmin::DiskMetricLastMinute,
        s3lite_madmin::DiskMetric,
        s3lite_madmin::OSMetricsLastMinute,
        s3lite_madmin::OSMetrics,
        s3lite_madmin::BatchJobMetrics,
        s3lite_madmin::JobMetric,
        s3lite_madmin::KeyRotationInfo,
        s3lite_madmin::ExpirationInfo,
        s3lite_madmin::CatalogInfo,
        s3lite_madmin::SiteResyncMetrics,
        s3lite_madmin::NetMetrics,
        s3lite_madmin::ClientPerfExtraTime,
        s3lite_madmin::Timings,
        s3lite_madmin::SpeedTestStatServer,
        s3lite_madmin::SpeedTestStats,
        s3lite_madmin::SpeedTestResult,
        s3lite_madmin::DriveSpeedTestOpts,
        s3lite_madmin::DrivePerf,
        s3lite_madmin::DriveSpeedTestResult,
        s3lite_madmin::NetperfNodeResult,
        s3lite_madmin::NetperfResult,
        s3lite_madmin::SiteNetPerfNodeResult,
        s3lite_madmin::SiteNetPerfResult,
        s3lite_madmin::PeerSite,
        s3lite_madmin::BucketBandwidth,
        s3lite_madmin::PeerInfo,
        s3lite_madmin::SiteReplicationInfo,
        s3lite_madmin::SRAddOptions,
        s3lite_madmin::SREditOptions,
        s3lite_madmin::SRPeerJoinReq,
        s3lite_madmin::SRRemoveReq,
        s3lite_madmin::SRStateEditReq,
        s3lite_madmin::SRStateInfo,
        s3lite_madmin::ReplicateAddStatus,
        s3lite_madmin::ReplicateRemoveStatus,
        s3lite_madmin::ReplicateEditStatus,
        s3lite_madmin::SRBucketMeta,
        s3lite_madmin::SRBucketInfo,
        s3lite_madmin::SRPolicyMapping,
        s3lite_madmin::SRIAMPolicy,
        s3lite_madmin::SRIAMUser,
        s3lite_madmin::SRGroupInfo,
        s3lite_madmin::SRSvcAccCreate,
        s3lite_madmin::SRSvcAccUpdate,
        s3lite_madmin::SRSvcAccDelete,
        s3lite_madmin::SRSvcAccChange,
        s3lite_madmin::SRSTSCredential,
        s3lite_madmin::ILMExpiryRule,
        s3lite_madmin::SRIAMItem,
        s3lite_madmin::SRStatusOptions,
        s3lite_madmin::SRBucketStatsSummary,
        s3lite_madmin::SRPolicyStatsSummary,
        s3lite_madmin::SRUserStatsSummary,
        s3lite_madmin::SRGroupStatsSummary,
        s3lite_madmin::SRILMExpiryStatsSummary,
        s3lite_madmin::SRSiteSummary,
        s3lite_madmin::ResyncBucketStatus,
        s3lite_madmin::SRResyncOpStatus,
        s3lite_madmin::RStat,
        s3lite_madmin::TimedErrStats,
        s3lite_madmin::LatencyStat,
        s3lite_madmin::XferStats,
        s3lite_madmin::WorkerStat,
        s3lite_madmin::QStat,
        s3lite_madmin::InQueueMetric,
        s3lite_madmin::ReplProxyMetric,
        s3lite_madmin::Counter,
        s3lite_madmin::ReplMRFStats,
        s3lite_madmin::DowntimeStat,
        s3lite_madmin::DowntimeInfo,
        s3lite_madmin::ReplicateInfo,
        s3lite_madmin::ProxyMetric,
        s3lite_madmin::ReplDiffOpts,
        s3lite_madmin::TgtDiffInfo,
        s3lite_madmin::ReplicationMRF,
        s3lite_madmin::ServicePrincipalAuth,
        s3lite_madmin::TierCreds,
        s3lite_madmin::TierAzure,
        s3lite_madmin::TierGCS,
        s3lite_madmin::TierSrv,
        s3lite_madmin::TierS3,
        s3lite_madmin::TierConfig,
        s3lite_madmin::TierStats,
        s3lite_madmin::DailyTierStats,
        s3lite_madmin::TierInfo,
        s3lite_madmin::TraceType,
        s3lite_madmin::TraceInfo,
        s3lite_madmin::TraceHTTPStats,
        s3lite_madmin::TraceCallStats,
        s3lite_madmin::TraceRequestInfo,
        s3lite_madmin::TraceResponseInfo,
        s3lite_madmin::ServiceTraceOpts,
        s3lite_madmin::UserAuthInfo,
        s3lite_madmin::UserInfo,
        s3lite_madmin::AddOrUpdateUserReq,
        s3lite_madmin::GroupAddRemove,
        s3lite_madmin::GroupDesc,
        s3lite_madmin::AddServiceAccountReq,
        s3lite_madmin::AddServiceAccountResp,
        s3lite_madmin::ServiceAccountInfo,
        s3lite_madmin::ListServiceAccountsResp,
        s3lite_madmin::UpdateServiceAccountReq,
        s3lite_madmin::InfoServiceAccountResp,
        s3lite_madmin::OpenIDSpecificAccessKeyInfo,
        s3lite_madmin::LDAPSpecificAccessKeyInfo,
        s3lite_madmin::InfoAccessKeyResp,
        s3lite_madmin::ListAccessKeysResp,
        s3lite_madmin::ListAccessKeysLDAPResp,
        s3lite_madmin::OpenIDUserAccessKeys,
        s3lite_madmin::ListAccessKeysOpenIDResp,
        s3lite_madmin::PolicyInfo,
        s3lite_madmin::PolicyAssociationReq,
        s3lite_madmin::PolicyAssociationResp,
        s3lite_madmin::PolicyEntitiesQuery,
        s3lite_madmin::UserPolicyEntities,
        s3lite_madmin::GroupPolicyEntities,
        s3lite_madmin::PolicyEntities,
        s3lite_madmin::PolicyEntitiesResult,
        s3lite_madmin::IAMEntities,
        s3lite_madmin::IAMErrEntities,
        s3lite_madmin::ImportIAMResult,
    ],
    plain: [
        s3lite_madmin::BucketDetails,
        s3lite_madmin::BucketAccessInfo,
        s3lite_madmin::AccountInfo,
        s3lite_madmin::ServerPeerUpdateStatus,
        s3lite_madmin::ServerUpdateStatusV2,
        s3lite_madmin::BatchJobStatus,
        s3lite_madmin::SrvInfo,
        s3lite_madmin::SrvHealthInfo,
        s3lite_madmin::HealthInfo,
        s3lite_madmin::KMSStatus,
        s3lite_madmin::Metrics,
        s3lite_madmin::RealtimeMetrics,
        s3lite_madmin::MemMetrics,
        s3lite_madmin::CPUMetrics,
        s3lite_madmin::SRInfo,
        s3lite_madmin::SRStatusInfo,
        s3lite_madmin::SRMetric,
        s3lite_madmin::SRMetricsSummary,
    ]
}

#[test]
fn every_dto_round_trips_default_and_filled() {
    let mut failures = Vec::new();
    let mut filled_total = 0;
    for (name, case) in cases() {
        match case() {
            Ok(n) => filled_total += n,
            Err(e) => failures.push(format!("{}: {}", name, e)),
        }
    }
    assert!(failures.is_empty(), "{} failing types:
{}", failures.len(), failures.join("
"));
    assert!(filled_total > 1000, "only {} leaves were exercised", filled_total);
}
