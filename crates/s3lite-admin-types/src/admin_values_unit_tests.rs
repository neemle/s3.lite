use crate::nullable_map::WireMap;
use crate::*;
use serde_json::json;
use std::borrow::Cow;
use std::collections::HashMap;
use std::time::Duration;

#[test]
fn batch_job_lists_distinguish_no_jobs_and_preserve_a_jobs_category_and_duration() {
    let empty: ListBatchJobsResult = serde_json::from_value(json!({"jobs": null})).unwrap();
    assert!(empty.jobs.is_empty());
    assert_eq!(serde_json::to_value(empty).unwrap(), json!({"jobs": null}));

    let report: ListBatchJobsResult = serde_json::from_value(json!({
        "jobs": [{"id": "batch-42", "type": "expire", "user": "operator", "elapsed": 1200000}]
    }))
    .unwrap();
    let job = &report.jobs[0];
    assert_eq!(job.type_, BATCH_JOB_EXPIRE);
    assert_eq!(job.elapsed, Duration::from_micros(1200));
    assert_eq!(serde_json::to_value(&report).unwrap()["jobs"][0]["elapsed"], 1200000);

    for (name, category) in [
        ("replicate", BATCH_JOB_REPLICATE),
        ("keyrotate", BATCH_JOB_KEY_ROTATE),
        ("expire", BATCH_JOB_EXPIRE),
        ("catalog", BATCH_JOB_CATALOG),
        ("", BatchJobType::default()),
    ] {
        let owned = name.to_string();
        assert_eq!(BatchJobType::from(name), category);
        assert_eq!(BatchJobType::from(&owned), category);
        assert_eq!(BatchJobType::from(owned.clone()), category);
        assert!(category == *name && category == name && category == owned);
        assert_eq!(category.as_str(), name);
        assert_eq!(category.string(), name);
        assert_eq!(category.to_string(), name);
    }
    let newer: BatchJobType = serde_json::from_value(json!("verify")).unwrap();
    assert_eq!(serde_json::to_value(newer).unwrap(), "verify");
    assert!(serde_json::from_value::<BatchJobType>(json!(3)).is_err());
}

#[test]
fn a_latency_sample_reports_sorted_percentiles_and_both_extremes() {
    let empty: TimeDurations = serde_json::from_value(json!(null)).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.measure(), Timings::default());
    assert!(serde_json::from_value::<TimeDurations>(json!(["4ms"])).is_err());
    let mut samples = TimeDurations::from(vec![Duration::from_millis(4), Duration::from_millis(1)]);
    samples.extend([Duration::from_millis(3), Duration::from_millis(2)]);
    samples.swap(0, 1);
    let expected = samples.measure();
    assert_eq!(
        (expected.min, expected.max, expected.range),
        (1_000_000, 4_000_000, 3_000_000)
    );
    assert_eq!((expected.avg, expected.std_dev), (2_500_000, 1_118_034));
    assert_eq!(
        (expected.p50, expected.p75, expected.p95, expected.p99, expected.p999),
        (3_000_000, 4_000_000, 4_000_000, 4_000_000, 4_000_000)
    );
    assert_eq!((expected.short5p, expected.long5p), (1_000_000, 4_000_000));
    let wire = serde_json::to_value(&samples).unwrap();
    assert_eq!(wire, json!([1000000, 4000000, 3000000, 2000000]));
    assert_eq!(serde_json::from_value::<TimeDurations>(wire).unwrap(), samples);
    assert!(serde_json::from_value::<TimeDurations>(json!(["2ms"])).is_err());
}

#[test]
fn truncated_wire_output_reports_io_errors_at_container_and_entry_boundaries() {
    let buckets: WireMap<String, u64> = [("reports".into(), 2048)].into_iter().collect();
    let mut output = [0; 16];
    serde_json::to_writer(output.as_mut_slice(), &buckets).unwrap();
    assert_eq!(&output, br#"{"reports":2048}"#);
    serde_json::to_writer(&mut output[..4], &WireMap::<String, u64>::nil()).unwrap();
    assert_eq!(&output[..4], b"null");
    for limit in [0, 2] {
        let error = serde_json::to_writer(&mut output[..limit], &buckets).unwrap_err();
        assert_eq!(error.io_error_kind(), Some(std::io::ErrorKind::WriteZero));
    }

    let measurements = TimeDurations::from(vec![Duration::from_micros(15)]);
    serde_json::to_writer(&mut output[..7], &measurements).unwrap();
    assert_eq!(&output[..7], b"[15000]");
    for limit in [0, 2] {
        let error = serde_json::to_writer(&mut output[..limit], &measurements).unwrap_err();
        assert_eq!(error.io_error_kind(), Some(std::io::ErrorKind::WriteZero));
    }
}

#[test]
fn a_speed_report_encodes_no_servers_as_nil_and_keeps_named_server_results() {
    let mut stats: SpeedTestStats = serde_json::from_value(json!({"servers": null})).unwrap();
    assert!(stats.servers.is_empty());
    assert!(serde_json::to_value(&stats).unwrap()["servers"].is_null());
    stats.servers.push(SpeedTestStatServer {
        endpoint: "archive.example.test:9000".into(),
        throughput_per_sec: 4_194_304,
        objects_per_sec: 4,
        ..Default::default()
    });
    let response = serde_json::to_value(&stats).unwrap();
    assert_eq!(response["servers"][0]["throughputPerSec"], 4_194_304);
    assert_eq!(serde_json::from_value::<SpeedTestStats>(response).unwrap(), stats);
}

#[test]
fn a_reference_map_keeps_nil_and_empty_distinct_and_writes_present_keys_in_order() {
    type Counters = WireMap<String, u64>;
    let mut unset = Counters::nil();
    let empty = Counters::make();
    assert!(unset.is_nil() && unset.is_empty());
    assert!(!empty.is_nil());
    assert_eq!(unset, empty);
    assert_eq!(serde_json::to_string(&unset).unwrap(), "null");
    assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
    unset.insert("put".to_string(), 12);
    unset.insert("get".to_string(), 31);
    assert!(!unset.is_nil());
    assert_eq!(serde_json::to_string(&unset).unwrap(), r#"{"get":31,"put":12}"#);

    let decoded: Counters = serde_json::from_str(r#"{"put":12,"get":31}"#).unwrap();
    assert_eq!(decoded, unset);
    assert_eq!((&decoded).into_iter().map(|(_, value)| value).sum::<u64>(), 43);
    let plain: HashMap<_, _> = decoded.into_iter().collect();
    assert_eq!(Counters::from(plain.clone()), unset);
    assert_eq!(plain.into_iter().collect::<Counters>(), unset);
    assert!(serde_json::from_str::<Counters>("null").unwrap().is_nil());
    assert!(serde_json::from_str::<Counters>("[]").is_err());
}

#[test]
fn a_policy_association_requires_policy_names_and_exactly_one_identity() {
    let mut association = PolicyAssociationReq::default();
    assert_eq!(
        association.is_valid().unwrap_err().to_string(),
        "no policy names were given"
    );
    association.policies = vec!["readwrite".into(), String::new()];
    assert_eq!(
        association.is_valid().unwrap_err().to_string(),
        "an empty policy name was given"
    );
    association.policies.pop();
    assert_eq!(
        association.is_valid().unwrap_err().to_string(),
        "no user or group association was given"
    );
    association.user = "operator".into();
    association.is_valid().unwrap();
    association.group = "analytics".into();
    assert_eq!(
        association.is_valid().unwrap_err().to_string(),
        "either a group or a user association must be given, not both"
    );
    association.user.clear();
    association.is_valid().unwrap();
    assert_eq!(
        serde_json::to_value(association).unwrap(),
        json!({"policies": ["readwrite"], "group": "analytics"})
    );
}

#[test]
fn service_account_requests_validate_description_status_and_embedded_policy() {
    let mut add = AddServiceAccountReq {
        name: format!("a{}", "x".repeat(31)),
        comment: "x".repeat(257),
        ..Default::default()
    };
    assert_eq!(
        add.ensure_valid().unwrap_err().to_string(),
        "description must be at most 256 characters"
    );
    add.description = "invoices ingest".into();
    add.ensure_valid().unwrap();
    add.name.push('x');
    assert_eq!(
        add.ensure_valid().unwrap_err().to_string(),
        "name must be at most 32 characters"
    );

    let mut update: UpdateServiceAccountReq = serde_json::from_value(json!({
        "newName": "ingest",
        "newStatus": "off",
        "newPolicy": {"Version": "2012-10-17", "Statement": []}
    }))
    .unwrap();
    update.ensure_valid().unwrap();
    assert_eq!(
        serde_json::to_value(&update).unwrap()["newPolicy"],
        json!({"Version": "2012-10-17", "Statement": []})
    );
    update.new_status = "pending".into();
    assert_eq!(
        update.ensure_valid().unwrap_err().to_string(),
        "status must be either on or off"
    );
    update.new_status = "enabled".into();
    update.new_name = "x".repeat(33);
    assert_eq!(
        update.ensure_valid().unwrap_err().to_string(),
        "name must be at most 32 characters"
    );
    update.new_name.clear();
    update.new_description = "x".repeat(257);
    assert_eq!(
        update.ensure_valid().unwrap_err().to_string(),
        "description must be at most 256 characters"
    );
    let no_policy: UpdateServiceAccountReq = serde_json::from_value(json!({"newPolicy": null})).unwrap();
    assert!(no_policy.new_policy.is_empty());
    no_policy.ensure_valid().unwrap();
}

#[test]
fn iam_import_preserves_the_failed_identity_policy_and_error_text() {
    let user = IAMErrEntity {
        name: "operator".into(),
        error: anyhow::anyhow!("identity already exists").into(),
    };
    let policy = IAMErrPolicyEntity {
        name: "analytics".into(),
        policies: vec!["readonly".into()],
        error: anyhow::anyhow!("policy not found").into(),
    };
    let user_json = serde_json::to_value(&user).unwrap();
    let policy_json = serde_json::to_value(&policy).unwrap();
    assert_eq!(user_json["error"], "identity already exists");
    assert_eq!(policy_json["policies"], json!(["readonly"]));
    assert_eq!(policy_json["error"], "policy not found");
    assert_eq!(serde_json::from_value::<IAMErrEntity>(user_json).unwrap(), user);
    assert_eq!(
        serde_json::from_value::<IAMErrPolicyEntity>(policy_json).unwrap(),
        policy
    );
    assert_ne!(
        IAMErrEntity {
            name: "different-user".into(),
            ..user.clone()
        },
        user
    );
    assert_ne!(
        IAMErrPolicyEntity {
            name: "different-group".into(),
            ..policy.clone()
        },
        policy
    );
    assert_ne!(
        IAMErrPolicyEntity {
            policies: vec!["writeonly".into()],
            ..policy.clone()
        },
        policy
    );
    assert!(serde_json::from_value::<IAMErrEntity>(json!({"name": "operator", "error": false})).is_err());
    assert!(
        serde_json::from_value::<IAMErrPolicyEntity>(json!({"name": "analytics", "policies": "readonly"})).is_err()
    );
    assert!(IAMErrEntity::default().name.is_empty());
    assert!(IAMErrPolicyEntity::default().policies.is_empty());
}

#[test]
fn iam_status_values_work_as_owned_or_static_names_and_round_trip_as_strings() {
    macro_rules! check_status {
        ($type:ty, $name:literal, $constant:expr) => {{
            let owned = $name.to_string();
            let from_form = <$type>::from(owned.clone());
            assert_eq!(from_form, $constant);
            assert!(from_form == *$name && from_form == $name && from_form == owned);
            assert_eq!(<$type>::from($name), <$type>::from(&owned));
            assert_eq!(<$type>::from(Cow::Borrowed($name)), from_form);
            assert_eq!(from_form.as_str(), $name);
            assert_eq!(AsRef::<str>::as_ref(&from_form), $name);
            assert_eq!(from_form.string(), $name);
            assert_eq!(from_form.to_string(), $name);
            assert_eq!(String::from(from_form), $name);
            assert!(<$type>::default().is_empty());
            let json = serde_json::to_value(&$constant).unwrap();
            assert_eq!(json, $name);
            assert_eq!(serde_json::from_value::<$type>(json).unwrap(), $constant);
        }};
    }

    check_status!(AccountStatus, "enabled", ACCOUNT_ENABLED);
    check_status!(GroupStatus, "disabled", GROUP_DISABLED);
    let empty = serde_json::to_value(Credentials::default()).unwrap();
    assert_eq!(empty, json!({"expiration": "0001-01-01T00:00:00Z"}));
    let sentinel: Credentials = serde_json::from_value(json!({"expiration": "1970-01-01T00:00:00Z"})).unwrap();
    assert_eq!(
        serde_json::to_value(sentinel).unwrap()["expiration"],
        "1970-01-01T00:00:00Z"
    );
}
