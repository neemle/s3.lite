//! Rules that only show up on unusual input (one test per rule).
use s3lite_admin_types::ItemState;
use s3lite_admin_types::BackendTypeName;
use s3lite_admin_types::ProfilerType;
use s3lite_admin_types::QuotaType;
use s3lite_admin_types::AccountStatus;
use s3lite_admin_types::{
    AccountInfo, BucketQuota, BucketTarget, BucketTargets, CREDENTIALS_UPDATE_TYPE, Credentials,
    HARD_QUOTA, IAMErrPolicyEntity, PATH_UPDATE_TYPE, RStat, SYNC_UPDATE_TYPE,
    SiteNetPerfNodeResult, TimeDurations, WorkerStat, get_target_update_ops, metrics,
};
use s3lite_admin_types::batch::BatchJobType;
use s3lite_admin_types::info::{ERASURE_TYPE, ITEM_ONLINE, TimedAction};
use s3lite_admin_types::metrics::ScannerMetrics;
use s3lite_admin_types::tier::{
    AZURE, GCS, S3, SRV, ServicePrincipalAuth, TIER_CONFIG_VER, TierAzure, TierConfig,
    TierConfigError, TierCreds, TierGCS, TierS3, TierSrv, TierType,
};
use s3lite_admin_types::trace::{TraceInfo, TraceRequestInfo};
use base64::Engine as _;
use std::time::Duration;

#[test]
fn a_negative_duration_on_the_wire_is_zero() {
    let target: BucketTarget = serde_json::from_str(r#"{"healthCheckDuration":-5,"totalDowntime":-7}"#).unwrap();
    assert_eq!((target.health_check_duration, target.total_downtime), (Duration::ZERO, Duration::ZERO));
    let target: BucketTarget = serde_json::from_str(r#"{"healthCheckDuration":1500,"totalDowntime":2500}"#).unwrap();
    assert_eq!((target.health_check_duration, target.total_downtime), (Duration::from_nanos(1500), Duration::from_nanos(2500)));
}

#[test]
fn targets_are_empty_while_none_of_them_has_credentials() {
    assert!(BucketTargets::default().empty());
    let unset = BucketTarget { endpoint: "node:9000".into(), ..Default::default() };
    assert!(unset.empty(), "an endpoint without credentials is not a target");
    let credentials = Credentials { access_key: "access".into(), secret_key: "secret".into(), ..Default::default() };
    let set = BucketTarget { endpoint: "node:9000".into(), credentials, ..Default::default() };
    assert!(!set.empty());
    assert!(BucketTargets { targets: vec![unset.clone(), unset.clone()] }.empty());
    assert!(!BucketTargets { targets: vec![unset, set] }.empty());
}

#[test]
fn the_requested_target_updates_are_the_query_values_set_to_true() {
    let mut values = s3lite_urlkit::Values::new();
    values.set(CREDENTIALS_UPDATE_TYPE.0, "true");
    values.set(SYNC_UPDATE_TYPE.0, "false");
    values.set(PATH_UPDATE_TYPE.0, "true");
    let operations = get_target_update_ops(&values);
    assert_eq!(operations, vec![CREDENTIALS_UPDATE_TYPE, PATH_UPDATE_TYPE]);
    assert_eq!(format!("{}", operations[0]), CREDENTIALS_UPDATE_TYPE.0);
    assert!(get_target_update_ops(&s3lite_urlkit::Values::new()).is_empty());
}

#[test]
fn only_a_hard_quota_is_a_valid_quota_type_and_an_empty_quota_is_always_valid() {
    assert!(HARD_QUOTA.is_valid());
    assert!(!QuotaType::default().is_valid());
    assert!(BucketQuota { quota: 5, type_: HARD_QUOTA, ..Default::default() }.is_valid());
    assert!(!BucketQuota { quota: 5, ..Default::default() }.is_valid());
    assert!(BucketQuota::default().is_valid());
}

#[test]
fn the_average_of_a_timed_action_is_its_time_over_its_count() {
    assert_eq!(TimedAction::default().avg(), Duration::ZERO);
    let action = TimedAction { count: 4, acc_time: 1000, ..Default::default() };
    assert_eq!(action.avg(), Duration::from_nanos(250));
}

#[test]
fn a_static_name_is_read_from_text_only() {
    assert!(serde_json::from_str::<BackendTypeName>("5").is_err());
    assert!(serde_json::from_str::<ItemState>("[]").is_err());
    assert!(serde_json::from_str::<ProfilerType>("null").is_err());
    assert_eq!(serde_json::from_str::<ItemState>("\"online\"").unwrap().0, "online");
}

#[test]
fn a_static_name_prints_compares_and_converts() {
    assert_eq!(ERASURE_TYPE.as_str(), "Erasure");
    assert_eq!(format!("{ERASURE_TYPE}"), "Erasure");
    assert!(PartialEq::<str>::eq(&ERASURE_TYPE, "Erasure"));
    assert!(ERASURE_TYPE == "Erasure");
    assert!(ERASURE_TYPE == String::from("Erasure"));
    assert!(ITEM_ONLINE != "offline");
    assert_eq!(BackendTypeName::default().as_str(), "");
}

#[test]
fn a_float_of_a_worker_stat_is_written_the_way_go_writes_it() {
    let text = |avg: f32| serde_json::to_string(&WorkerStat { curr: 1, avg, max: 2 }).unwrap();
    assert_eq!(text(12.0), r#"{"curr":1,"avg":12,"max":2}"#);
    assert_eq!(text(1.5), r#"{"curr":1,"avg":1.5,"max":2}"#);
    assert_eq!(text(1e8), r#"{"curr":1,"avg":100000000.0,"max":2}"#);
}

#[test]
fn scanner_actions_of_two_nodes_keep_the_smallest_known_minimum_and_the_largest_maximum() {
    let action = |count, min_time, max_time| TimedAction { count, min_time, max_time, ..Default::default() };
    let scanner = |actions: Vec<TimedAction>| {
        let mut metrics = ScannerMetrics::default();
        metrics.last_minute.actions = actions.into_iter().map(|action| ("scan".to_string(), action)).collect();
        metrics
    };
    let mut merged = scanner(vec![action(1, 0, 5)]);
    merged.merge(&scanner(vec![action(1, 0, 9)]));
    assert_eq!(merged.last_minute.actions["scan"].min_time, 0, "nobody knows a minimum yet");
    merged.merge(&scanner(vec![action(1, 7, 2)]));
    merged.merge(&scanner(vec![action(1, 3, 2)]));
    merged.merge(&scanner(vec![action(1, 8, 2)]));
    let total = &merged.last_minute.actions["scan"];
    assert_eq!((total.count, total.min_time, total.max_time), (5, 3, 9));
}

#[test]
fn a_float_of_a_replication_stat_is_written_the_way_go_writes_it() {
    let count = |count: f64| serde_json::to_value(RStat { count, ..Default::default() }).unwrap()["count"].clone();
    assert!(count(12.0).is_i64(), "an integral float is written as an integer");
    assert!(count(1.5).is_f64());
    assert!(count(1e16).is_f64(), "a float too big for an exact integer stays a float");
}

#[test]
fn a_service_principal_is_enabled_by_any_of_its_details() {
    assert!(!TierAzure::default().is_sp_enabled());
    for set in [
        |auth: &mut ServicePrincipalAuth| auth.tenant_id = "tenant".into(),
        |auth: &mut ServicePrincipalAuth| auth.client_id = "client".into(),
        |auth: &mut ServicePrincipalAuth| auth.client_secret = "secret".into(),
    ] {
        let mut azure = TierAzure::default();
        set(&mut azure.sp_auth);
        assert!(azure.is_sp_enabled());
    }
}

#[test]
fn a_tier_config_must_carry_the_version_a_name_and_the_settings_of_its_type() {
    let config = |type_: TierType| TierConfig { version: TIER_CONFIG_VER.into(), type_, name: "WARM".into(), ..Default::default() };
    let kind = |error: anyhow::Error| error.downcast::<TierConfigError>().unwrap();
    assert!(matches!(kind(TierConfig { version: "v0".into(), ..config(S3) }.ensure_valid().unwrap_err()), TierConfigError::InvalidConfigVersion));
    assert!(matches!(kind(TierConfig { name: String::new(), ..config(S3) }.ensure_valid().unwrap_err()), TierConfigError::NameEmpty));

    assert!(TierConfig { s3: Some(Default::default()), ..config(S3) }.ensure_valid().is_ok());
    assert!(TierConfig { azure: Some(Default::default()), ..config(AZURE) }.ensure_valid().is_ok());
    assert!(TierConfig { gcs: Some(Default::default()), ..config(GCS) }.ensure_valid().is_ok());
    assert!(TierConfig { srv: Some(Default::default()), ..config(SRV) }.ensure_valid().is_ok());
    for type_ in [S3, AZURE, GCS, SRV] {
        assert!(matches!(kind(config(type_).ensure_valid().unwrap_err()), TierConfigError::InvalidConfig), "{type_:?} without its settings");
    }
    assert!(matches!(kind(config(TierType(99)).ensure_valid().unwrap_err()), TierConfigError::TypeUnsupported));
}

/// `bytes` (a msgpack map) with one more entry, `"zz": 1`, that no codec knows.
fn with_unknown_field(bytes: &[u8]) -> Vec<u8> {
    let mut extended = bytes.to_vec();
    match bytes[0] {
        header @ 0x80..=0x8e => extended[0] = header + 1,
        0xde => {
            let count = u16::from_be_bytes([bytes[1], bytes[2]]) + 1;
            extended[1..3].copy_from_slice(&count.to_be_bytes());
        }
        other => panic!("not a msgpack map: {other:#x}"),
    }
    extended.extend_from_slice(&[0xa2, b'z', b'z', 0x01]);
    extended
}

#[test]
fn the_tier_codecs_read_the_name_of_a_tier_that_a_peer_sends() {
    let name_only = [0x81, 0xa4, b'N', b'a', b'm', b'e', 0xa1, b'x'];
    macro_rules! reads_the_name {
        ($($type:ty),*) => {$({
            let mut decoded = <$type>::default();
            assert!(decoded.unmarshal_msg(&name_only).unwrap().is_empty(), stringify!($type));
            assert_eq!(decoded.name, "x", stringify!($type));
        })*};
    }
    reads_the_name!(TierAzure, TierGCS, TierSrv, TierS3);
}

#[test]
fn the_tier_codecs_skip_the_fields_they_do_not_know() {
    macro_rules! skips_unknown_fields {
        ($($type:ty),*) => {$({
            let sample = <$type>::default();
            let bytes = sample.marshal_msg(Vec::new()).unwrap();
            let mut decoded = <$type>::default();
            assert!(decoded.unmarshal_msg(&with_unknown_field(&bytes)).unwrap().is_empty(), stringify!($type));
            assert_eq!(decoded.marshal_msg(Vec::new()).unwrap(), bytes, stringify!($type));
        })*};
    }
    skips_unknown_fields!(ServicePrincipalAuth, TierAzure, TierGCS, TierSrv, TierS3, TierConfig);
}

#[test]
fn errored_policy_entities_are_equal_when_name_policies_and_error_text_are_equal() {
    let entity = |name: &str, policies: &[&str], error: &str| IAMErrPolicyEntity {
        name: name.to_string(),
        policies: policies.iter().map(ToString::to_string).collect(),
        error: anyhow::anyhow!(error.to_string()).into(),
    };
    assert!(entity("alice", &["readonly"], "gone") == entity("alice", &["readonly"], "gone"));
    assert!(entity("alice", &["readonly"], "gone") != entity("bob", &["readonly"], "gone"));
    assert!(entity("alice", &["readonly"], "gone") != entity("alice", &["writeonly"], "gone"));
    assert!(entity("alice", &["readonly"], "gone") != entity("alice", &["readonly"], "other"));
}

/// A writer that accepts `budget` writes and fails the next one.
struct FailingWriter {
    budget: usize,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.budget == 0 {
            return Err(std::io::Error::other("sink failed"));
        }
        self.budget -= 1;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// How many writes a value needs: every write of a serialization can be the one that fails, and each failure is an error.
fn every_write_can_fail<T: serde::Serialize>(value: &T) -> usize {
    let mut budget = 0;
    while serde_json::to_writer(FailingWriter { budget }, value).is_err() {
        budget += 1;
    }
    budget
}

#[test]
fn collections_and_durations_fail_with_the_writer_they_serialize_into() {
    use s3lite_admin_types::gomap::GoMap;
    let map = GoMap::from(std::collections::HashMap::from([("a".to_string(), 1u64), ("b".to_string(), 2u64)]));
    assert!(every_write_can_fail(&map) > 3);
    let durations = TimeDurations(vec![Duration::from_nanos(5), Duration::from_nanos(7)]);
    assert!(every_write_can_fail(&durations) > 3);
}

#[test]
fn json_helpers_read_their_kinds_and_refuse_the_wrong_ones() {
    // durations in nanoseconds: negative ones are zero, a text is no duration
    assert!(serde_json::from_str::<SiteNetPerfNodeResult>(r#"{"txTotalDuration":-5,"rxTotalDuration":7}"#).is_ok());
    assert!(serde_json::from_str::<SiteNetPerfNodeResult>(r#"{"txTotalDuration":"x"}"#).is_err());
    assert!(serde_json::from_str::<BucketTarget>(r#"{"healthCheckDuration":-5,"totalDowntime":3}"#).is_ok());
    assert!(serde_json::from_str::<BucketTarget>(r#"{"healthCheckDuration":"x"}"#).is_err());
    assert!(serde_json::from_str::<TraceInfo>(r#"{"dur":-5}"#).is_ok() && serde_json::from_str::<TraceInfo>(r#"{"dur":"x"}"#).is_err());
    assert!(serde_json::from_str::<TimeDurations>("[1,-2]").is_ok() && serde_json::from_str::<TimeDurations>("null").is_ok());
    assert!(serde_json::from_str::<TimeDurations>("5").is_err());
    // texts that name a type
    assert!(serde_json::from_str::<BatchJobType>(r#""replicate""#).is_ok() && serde_json::from_str::<BatchJobType>("5").is_err());
    assert!(serde_json::from_str::<TierType>(r#""s3""#).is_ok() && serde_json::from_str::<TierType>("5").is_err());
    assert!(serde_json::from_str::<AccountStatus>(r#""on""#).is_ok() && serde_json::from_str::<AccountStatus>("[]").is_err());
    // base64 bodies, headers
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":null,"headers":null}"#).is_ok());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":"AAEC","headers":{"X-A":["v"],"X-B":null}}"#).is_ok());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":5}"#).is_err());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"body":"!!"}"#).is_err());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"headers":{"bad name":["v"]}}"#).is_err());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"headers":{"x-a":["\u0001"]}}"#).is_err());
    assert!(serde_json::from_str::<TraceRequestInfo>(r#"{"headers":5}"#).is_err());
    assert!(serde_json::from_str::<TierCreds>(r#"{"creds":null}"#).is_ok() && serde_json::from_str::<TierCreds>(r#"{"creds":5}"#).is_err());
    // raw JSON members: null is empty, damaged JSON is an error, and a nil map is `null`
    assert!(serde_json::from_str::<AccountInfo>(r#"{"Policy":null}"#).is_ok() && serde_json::from_str::<AccountInfo>(r#"{"Policy":tru}"#).is_err());
    serde_json::to_writer(FailingWriter { budget: 100 }, &s3lite_admin_types::gomap::GoMap::<String, u64>::default()).expect("a nil map is one null");
}
