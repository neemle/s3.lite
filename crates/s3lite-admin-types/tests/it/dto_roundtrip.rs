//! Wire round trips of every serde DTO of the contract: a default value, then a value whose zero leaves were
//! replaced by non-zero ones (found by probing candidate leaves against the type's own deserializer), must survive
//! `value -> T -> value` and `T -> string -> T` unchanged.
use serde::de::{DeserializeOwned, Deserializer, Visitor};
use serde::Serialize;
use serde_json::{json, Value};

const CANDIDATES: [&str; 14] = [
    "{}", "\"x\"", "\"AAAA\"", "1", "true", "[\"x\"]", "[1]", "[{}]", "[true]", "{\"k\":\"x\"}", "{\"k\":1}", "{\"k\":{}}", "{\"k\":true}", "{\"k\":[\"x\"]}",
];

fn is_zero_leaf(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(test_bool) => !*test_bool,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(array) => array.is_empty(),
        Value::Object(object) => object.is_empty(),
    }
}

fn zero_leaves(value: &Value, ptr: &mut String, out: &mut Vec<String>) {
    match value {
        Value::Object(object) if !object.is_empty() => {
            for (k, child) in object {
                let keep = ptr.len();
                ptr.push('/');
                ptr.push_str(&k.replace('~', "~0").replace('/', "~1"));
                zero_leaves(child, ptr, out);
                ptr.truncate(keep);
            }
        }
        Value::Array(array) if !array.is_empty() => {
            for (i, child) in array.iter().enumerate() {
                let keep = ptr.len();
                ptr.push_str(&format!("/{i}"));
                zero_leaves(child, ptr, out);
                ptr.truncate(keep);
            }
        }
        other if is_zero_leaf(other) => out.push(ptr.clone()),
        _ => {}
    }
}

fn candidates_for(value: &Value) -> Vec<Value> {
    match value {
        Value::Bool(_) => vec![json!(true)],
        Value::Number(n) if n.is_f64() => vec![json!(1.5), json!(1)],
        Value::Number(_) => vec![json!(1)],
        Value::String(_) => vec![json!("x")],
        _ => CANDIDATES.iter().map(|candidate| serde_json::from_str(candidate).unwrap()).collect(),
    }
}

fn renormalise<T: Serialize + DeserializeOwned>(root: &Value) -> Option<Value> {
    let decoded: T = serde_json::from_value(root.clone()).ok()?;
    serde_json::to_value(&decoded).ok()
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
        let has = root.as_object().is_none_or(|object| object.contains_key(key));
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

fn to_v<T: Serialize>(subject: &T) -> Result<Value, String> {
    serde_json::to_value(subject).map_err(|error| format!("serialize: {error}"))
}

fn from_v<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|error| format!("deserialize {value}: {error}"))
}

/// Round-trips the default and a filled instance of T; returns the number of filled leaves. `dup` copies a value,
/// `same` compares two values (types without `PartialEq` pass `None`).
pub fn check_with<T: Serialize + DeserializeOwned + Default + std::fmt::Debug>(dup: fn(&T) -> T, same: Option<fn(&T, &T) -> bool>) -> Result<usize, String> {
    let def = to_v(&T::default())?;
    if to_v(&from_v::<T>(&def)?)? != def {
        return Err("default value does not round trip".into());
    }
    check_empty_forms::<T>(&def)?;
    let mut filled = def;
    let n = fill::<T>(&mut filled);
    let decoded: T = from_v(&filled)?;
    let copy = dup(&decoded);
    if format!("{copy:?}").is_empty() {
        return Err("empty debug output".into());
    }
    check_same_values(same, &decoded, &copy, n, &filled)?;
    let out = to_v(&copy)?;
    if out != filled {
        return Err(format!("filled value changed on the wire: {filled} -> {out}"));
    }
    let text = serde_json::to_string(&decoded).map_err(|error| error.to_string())?;
    let again: T = serde_json::from_str(&text).map_err(|error| format!("from_str {text}: {error}"))?;
    if to_v(&again)? != filled {
        return Err("string round trip differs".into());
    }
    positional_form::<T>(&filled)?;
    Ok(n)
}

/// The empty object and the empty array are both the default value (when the type accepts them at all).
fn check_empty_forms<T: Serialize + DeserializeOwned>(def: &Value) -> Result<(), String> {
    // a document without any key is the default value (or the type has required fields)
    if let Ok(decoded) = serde_json::from_str::<T>("{}")
        && to_v(&decoded)? != *def {
            return Err("{} does not decode to the default value".into());
        }
    // the positional (array) form of a struct whose fields all have defaults is the default value too
    if let Ok(decoded) = serde_json::from_str::<T>("[]")
        && (to_v(&decoded)? != *def || to_v(&from_v::<T>(&json!([]))?)? != *def) {
            return Err("[] does not decode to the default value".into());
        }
    Ok(())
}

fn check_same_values<T: Default + std::fmt::Debug>(same: Option<fn(&T, &T) -> bool>, decoded: &T, copy: &T, n: usize, filled: &Value) -> Result<(), String> {
    if let Some(same) = same
        && (!same(decoded, copy) || (n > 0 && same(decoded, &T::default()))) {
            return Err(format!("PartialEq does not see the filled leaves (n={n}, filled={filled}, value={decoded:?})"));
        }
    Ok(())
}

/// A struct is also readable from an array of its fields (serde derives a sequence form for every struct). Go never
/// sends one, so only decoding must not fail in a way other than an error, and a decoded value must serialize.
fn positional_form<T: Serialize + DeserializeOwned>(filled: &Value) -> Result<(), String> {
    let Some(fields) = filled.as_object() else { return Ok(()) };
    let array = Value::Array(fields.values().cloned().collect());
    for decoded in [serde_json::from_value::<T>(array.clone()), serde_json::from_str::<T>(&array.to_string())].into_iter().flatten() {
        to_v(&decoded)?;
    }
    Ok(())
}

type Case = (&'static str, fn() -> Result<usize, String>);

fn check_eq<T: Serialize + DeserializeOwned + Default + Clone + PartialEq + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, Some(|left, right| left == right))
}

fn check_plain<T: Serialize + DeserializeOwned + Default + Clone + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, None)
}

macro_rules! all_types {
    (eq: [$($e:ty),* $(,)?], plain: [$($p:ty),* $(,)?]) => {
        fn cases() -> Vec<Case> {
            let mut case_list: Vec<Case> = vec![$((stringify!($e), check_eq::<$e> as fn() -> Result<usize, String>)),*];
            case_list.extend([$((stringify!($p), check_plain::<$p> as fn() -> Result<usize, String>)),*]);
            // manual Default implementations
            case_list.push(("log::Entry", check_eq::<s3lite_admin_types::logger::log::Entry> as fn() -> Result<usize, String>));
            case_list.push(("audit::Entry", check_eq::<s3lite_admin_types::logger::audit::Entry> as fn() -> Result<usize, String>));
            case_list.push(("RPCMetrics", check_plain::<s3lite_admin_types::RPCMetrics> as fn() -> Result<usize, String>));
            case_list.push(("Credentials", check_eq::<s3lite_admin_types::Credentials> as fn() -> Result<usize, String>));
            // not Clone: copied through its wire form
            case_list.push(("DiffInfo", || check_with::<s3lite_admin_types::DiffInfo>(|diff_info| serde_json::from_value(serde_json::to_value(diff_info).unwrap()).unwrap(), None)));
            case_list
        }
    };
}

all_types! {
    eq: [
        s3lite_admin_types::AccountAccess,
        s3lite_admin_types::MetaStatus,
        s3lite_admin_types::BucketStatus,
        s3lite_admin_types::BucketMetaImportErrs,
        s3lite_admin_types::BatchJobResult,
        s3lite_admin_types::ListBatchJobsResult,
        s3lite_admin_types::ARN,
        s3lite_admin_types::BucketTarget,
        s3lite_admin_types::BucketTargets,
        s3lite_admin_types::BucketQuota,
        s3lite_admin_types::ConfigHistoryEntry,
        s3lite_admin_types::HealScanMode,
        s3lite_admin_types::HealOpts,
        s3lite_admin_types::HealStartSuccess,
        s3lite_admin_types::HealItemType,
        s3lite_admin_types::HealDriveInfo,
        s3lite_admin_types::HealResultDrives,
        s3lite_admin_types::HealResultItem,
        s3lite_admin_types::HealingDisk,
        s3lite_admin_types::SetStatus,
        s3lite_admin_types::MRFStatus,
        s3lite_admin_types::BgHealState,
        s3lite_admin_types::IDPListItem,
        s3lite_admin_types::IDPCfgInfo,
        s3lite_admin_types::IDPConfig,
        s3lite_admin_types::IDPSettings,
        s3lite_admin_types::LDAPSettings,
        s3lite_admin_types::OpenIDSettings,
        s3lite_admin_types::OpenIDProviderSettings,
        s3lite_admin_types::Buckets,
        s3lite_admin_types::Objects,
        s3lite_admin_types::Versions,
        s3lite_admin_types::DeleteMarkers,
        s3lite_admin_types::Usage,
        s3lite_admin_types::Status,
        s3lite_admin_types::LDAP,
        s3lite_admin_types::Services,
        s3lite_admin_types::BackendDisks,
        s3lite_admin_types::ErasureBackend,
        s3lite_admin_types::BackendInfo,
        s3lite_admin_types::StorageInfo,
        s3lite_admin_types::TimedAction,
        s3lite_admin_types::DiskMetrics,
        s3lite_admin_types::Disk,
        s3lite_admin_types::ErasureSetInfo,
        s3lite_admin_types::MemStats,
        s3lite_admin_types::GCStats,
        s3lite_admin_types::ServerProperties,
        s3lite_admin_types::InfoMessage,
        s3lite_admin_types::NodeCommon,
        s3lite_admin_types::SysErrors,
        s3lite_admin_types::SysService,
        s3lite_admin_types::SysServices,
        s3lite_admin_types::TimeInfo,
        s3lite_admin_types::SysConfig,
        s3lite_admin_types::CPU,
        s3lite_admin_types::CPUFreqStats,
        s3lite_admin_types::CPUs,
        s3lite_admin_types::Partition,
        s3lite_admin_types::Partitions,
        s3lite_admin_types::HostInfoStat,
        s3lite_admin_types::TemperatureStat,
        s3lite_admin_types::OSInfo,
        s3lite_admin_types::MemInfo,
        s3lite_admin_types::ProcInfo,
        s3lite_admin_types::NetSettings,
        s3lite_admin_types::NetInfo,
        s3lite_admin_types::KubernetesInfo,
        s3lite_admin_types::SysHealthInfo,
        s3lite_admin_types::SrvConfig,
        s3lite_admin_types::TLSCert,
        s3lite_admin_types::TLSInfo,
        s3lite_admin_types::ServerInfo,
        s3lite_admin_types::ClusterInfo,
        s3lite_admin_types::ClusterRegistrationInfo,
        s3lite_admin_types::LockEntry,
        s3lite_admin_types::LockEntries,
        s3lite_admin_types::ProcTimesStat,
        s3lite_admin_types::IOCountersStat,
        s3lite_admin_types::MemoryInfoStat,
        s3lite_admin_types::MemoryMapsStat,
        s3lite_admin_types::NumCtxSwitchesStat,
        s3lite_admin_types::PageFaultsStat,
        s3lite_admin_types::KMSState,
        s3lite_admin_types::KMSKeyStatus,
        s3lite_admin_types::KMSAPI,
        s3lite_admin_types::KMSKeyInfo,
        s3lite_admin_types::KMS,
        s3lite_admin_types::logger::LogMask,
        s3lite_admin_types::logger::LogKind,
        s3lite_admin_types::logger::log::ObjectVersion,
        s3lite_admin_types::logger::log::Args,
        s3lite_admin_types::logger::log::Trace,
        s3lite_admin_types::logger::log::API,
        s3lite_admin_types::logger::log::Info,
        s3lite_admin_types::logger::audit::ObjectVersion,
        s3lite_admin_types::logger::audit::EntryAPI,
        s3lite_admin_types::MetricType,
        s3lite_admin_types::RuntimeMetrics,
        s3lite_admin_types::Float64Histogram,
        s3lite_admin_types::ScannerMetricsLastMinute,
        s3lite_admin_types::ScannerMetrics,
        s3lite_admin_types::DiskIOStats,
        s3lite_admin_types::DiskMetricLastMinute,
        s3lite_admin_types::DiskMetric,
        s3lite_admin_types::OSMetricsLastMinute,
        s3lite_admin_types::OSMetrics,
        s3lite_admin_types::BatchJobMetrics,
        s3lite_admin_types::JobMetric,
        s3lite_admin_types::KeyRotationInfo,
        s3lite_admin_types::ExpirationInfo,
        s3lite_admin_types::CatalogInfo,
        s3lite_admin_types::SiteResyncMetrics,
        s3lite_admin_types::NetMetrics,
        s3lite_admin_types::Timings,
        s3lite_admin_types::SpeedTestStatServer,
        s3lite_admin_types::SpeedTestStats,
        s3lite_admin_types::SpeedTestResult,
        s3lite_admin_types::DriveSpeedTestOpts,
        s3lite_admin_types::DrivePerf,
        s3lite_admin_types::DriveSpeedTestResult,
        s3lite_admin_types::NetperfNodeResult,
        s3lite_admin_types::NetperfResult,
        s3lite_admin_types::SiteNetPerfNodeResult,
        s3lite_admin_types::SiteNetPerfResult,
        s3lite_admin_types::PeerSite,
        s3lite_admin_types::BucketBandwidth,
        s3lite_admin_types::PeerInfo,
        s3lite_admin_types::SiteReplicationInfo,
        s3lite_admin_types::SRAddOptions,
        s3lite_admin_types::SREditOptions,
        s3lite_admin_types::SRPeerJoinReq,
        s3lite_admin_types::SRRemoveReq,
        s3lite_admin_types::SRStateEditReq,
        s3lite_admin_types::SRStateInfo,
        s3lite_admin_types::ReplicateAddStatus,
        s3lite_admin_types::ReplicateRemoveStatus,
        s3lite_admin_types::ReplicateEditStatus,
        s3lite_admin_types::SRBucketMeta,
        s3lite_admin_types::SRBucketInfo,
        s3lite_admin_types::SRPolicyMapping,
        s3lite_admin_types::SRIAMPolicy,
        s3lite_admin_types::SRIAMUser,
        s3lite_admin_types::SRGroupInfo,
        s3lite_admin_types::SRSvcAccCreate,
        s3lite_admin_types::SRSvcAccUpdate,
        s3lite_admin_types::SRSvcAccDelete,
        s3lite_admin_types::SRSvcAccChange,
        s3lite_admin_types::SRSTSCredential,
        s3lite_admin_types::ILMExpiryRule,
        s3lite_admin_types::SRIAMItem,
        s3lite_admin_types::SRStatusOptions,
        s3lite_admin_types::SRBucketStatsSummary,
        s3lite_admin_types::SRPolicyStatsSummary,
        s3lite_admin_types::SRUserStatsSummary,
        s3lite_admin_types::SRGroupStatsSummary,
        s3lite_admin_types::SRILMExpiryStatsSummary,
        s3lite_admin_types::SRSiteSummary,
        s3lite_admin_types::ResyncBucketStatus,
        s3lite_admin_types::SRResyncOpStatus,
        s3lite_admin_types::RStat,
        s3lite_admin_types::TimedErrStats,
        s3lite_admin_types::LatencyStat,
        s3lite_admin_types::XferStats,
        s3lite_admin_types::WorkerStat,
        s3lite_admin_types::QStat,
        s3lite_admin_types::InQueueMetric,
        s3lite_admin_types::ReplProxyMetric,
        s3lite_admin_types::Counter,
        s3lite_admin_types::ReplMRFStats,
        s3lite_admin_types::DowntimeStat,
        s3lite_admin_types::DowntimeInfo,
        s3lite_admin_types::ReplicateInfo,
        s3lite_admin_types::ProxyMetric,
        s3lite_admin_types::ReplDiffOpts,
        s3lite_admin_types::TgtDiffInfo,
        s3lite_admin_types::ReplicationMRF,
        s3lite_admin_types::ServicePrincipalAuth,
        s3lite_admin_types::TierCreds,
        s3lite_admin_types::TierAzure,
        s3lite_admin_types::TierGCS,
        s3lite_admin_types::TierSrv,
        s3lite_admin_types::TierS3,
        s3lite_admin_types::TierConfig,
        s3lite_admin_types::TierStats,
        s3lite_admin_types::DailyTierStats,
        s3lite_admin_types::TierInfo,
        s3lite_admin_types::TraceType,
        s3lite_admin_types::TraceInfo,
        s3lite_admin_types::TraceHTTPStats,
        s3lite_admin_types::TraceCallStats,
        s3lite_admin_types::TraceRequestInfo,
        s3lite_admin_types::TraceResponseInfo,
        s3lite_admin_types::ServiceTraceOpts,
        s3lite_admin_types::UserAuthInfo,
        s3lite_admin_types::UserInfo,
        s3lite_admin_types::AddOrUpdateUserReq,
        s3lite_admin_types::GroupAddRemove,
        s3lite_admin_types::GroupDesc,
        s3lite_admin_types::AddServiceAccountReq,
        s3lite_admin_types::AddServiceAccountResp,
        s3lite_admin_types::ServiceAccountInfo,
        s3lite_admin_types::ListServiceAccountsResp,
        s3lite_admin_types::UpdateServiceAccountReq,
        s3lite_admin_types::InfoServiceAccountResp,
        s3lite_admin_types::OpenIDSpecificAccessKeyInfo,
        s3lite_admin_types::LDAPSpecificAccessKeyInfo,
        s3lite_admin_types::InfoAccessKeyResp,
        s3lite_admin_types::ListAccessKeysResp,
        s3lite_admin_types::ListAccessKeysLDAPResp,
        s3lite_admin_types::OpenIDUserAccessKeys,
        s3lite_admin_types::ListAccessKeysOpenIDResp,
        s3lite_admin_types::PolicyInfo,
        s3lite_admin_types::PolicyAssociationReq,
        s3lite_admin_types::PolicyAssociationResp,
        s3lite_admin_types::PolicyEntitiesQuery,
        s3lite_admin_types::UserPolicyEntities,
        s3lite_admin_types::GroupPolicyEntities,
        s3lite_admin_types::PolicyEntities,
        s3lite_admin_types::PolicyEntitiesResult,
        s3lite_admin_types::IAMEntities,
        s3lite_admin_types::IAMErrEntities,
        s3lite_admin_types::ImportIAMResult,
    ],
    plain: [
        s3lite_admin_types::BucketDetails,
        s3lite_admin_types::BucketAccessInfo,
        s3lite_admin_types::AccountInfo,
        s3lite_admin_types::ServerPeerUpdateStatus,
        s3lite_admin_types::ServerUpdateStatusV2,
        s3lite_admin_types::BatchJobStatus,
        s3lite_admin_types::SrvInfo,
        s3lite_admin_types::SrvHealthInfo,
        s3lite_admin_types::HealthInfo,
        s3lite_admin_types::KMSStatus,
        s3lite_admin_types::Metrics,
        s3lite_admin_types::RealtimeMetrics,
        s3lite_admin_types::MemMetrics,
        s3lite_admin_types::CPUMetrics,
        s3lite_admin_types::SRInfo,
        s3lite_admin_types::SRStatusInfo,
        s3lite_admin_types::SRMetric,
        s3lite_admin_types::SRMetricsSummary,
    ]
}

#[test]
fn every_dto_round_trips_default_and_filled() {
    let mut failures = Vec::new();
    let mut filled_total = 0;
    for (name, case) in cases() {
        match case() {
            Ok(n) => filled_total += n,
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(failures.is_empty(), "{} failing types:
{}", failures.len(), failures.join("
"));
    assert!(filled_total > 1000, "only {filled_total} leaves were exercised");
}
