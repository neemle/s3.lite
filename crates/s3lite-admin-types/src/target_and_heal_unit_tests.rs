use super::*;
use serde_json::json;
use std::time::Duration;

#[test]
fn a_replication_arn_preserves_an_unspecified_region_and_rejects_missing_parts() {
    let text = "arn:s3lite:replication::e86003e9:reports-copy";
    let arn = parse_arn(text).unwrap();
    assert!(arn.type_.is_valid());
    assert!(!arn.empty());
    assert_eq!(arn.region, "");
    assert_eq!(arn.id, "e86003e9");
    assert_eq!(arn.bucket, "reports-copy");
    assert_eq!(arn.to_string(), text);
    assert!(ARN::default().empty());
    assert!(!ServiceType::default().is_valid());

    for invalid in [
        "arn:aws:s3:::reports-copy",
        "arn:s3lite:replication::e86003e9",
        "arn:s3lite:replication:::reports-copy",
        "arn:s3lite:replication::e86003e9:",
    ] {
        assert!(parse_arn(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn an_update_selects_only_the_flags_explicitly_enabled_by_the_query() {
    let mut query = s3lite_urlkit::Values::new();
    query.set("path", "true");
    query.set("creds", "true");
    query.set("sync", "false");
    query.add_entry("sync", "true");
    query.set("bandwidth", "true");
    query.set("healthcheck", "false");
    let ops = get_target_update_ops(&query);
    assert_eq!(
        ops,
        [CREDENTIALS_UPDATE_TYPE, BANDWIDTH_LIMIT_UPDATE_TYPE, PATH_UPDATE_TYPE]
    );
    assert_eq!(ops[0].string(), "creds");
    assert_eq!(ops[2].to_string(), "path");
    assert!(get_target_update_ops(&s3lite_urlkit::Values::new()).is_empty());
}

#[test]
fn a_target_record_preserves_transport_options_and_legacy_empty_lists() {
    let legacy: BucketTargets = serde_json::from_value(json!({"Targets": null})).unwrap();
    assert!(legacy.empty());
    let targets: BucketTargets = serde_json::from_value(json!({"Targets": [
        {"endpoint": "backup.example:9000", "targetbucket": "reports-backup", "secure": true,
         "credentials": {"accessKey": "replication-user"}, "healthCheckDuration": 5_000_000_000_i64,
         "bandwidthlimit": 1_048_576}
    ]}))
    .unwrap();
    assert!(!targets.empty());
    let target = &targets.targets[0];
    assert_eq!(target.url().scheme, "https");
    assert_eq!(target.url().host, "backup.example:9000");
    assert_eq!(target.health_check_duration, Duration::from_secs(5));
    assert_eq!(target.to_string(), "backup.example:9000 reports-backup");
    assert_eq!(BucketTarget::default().url().scheme, "http");

    let encoded = serde_json::to_value(targets).unwrap();
    assert_eq!(encoded["targets"][0]["bandwidthlimit"], 1_048_576);
    let defaults = serde_json::to_value(BucketTarget::default()).unwrap();
    assert!(defaults.get("healthCheckDuration").is_none());
    assert!(defaults.get("bandwidthlimit").is_none());
    assert!(serde_json::from_value::<BucketTargets>(json!({"targets": {}})).is_err());
    let unchecked: BucketTarget = serde_json::from_value(json!({"healthCheckDuration": -1})).unwrap();
    assert_eq!(unchecked.health_check_duration, Duration::ZERO);
    assert!(serde_json::from_value::<BucketTarget>(json!({"healthCheckDuration": "5s"})).is_err());
}

#[test]
fn old_bucket_quota_records_require_a_type_only_when_the_limit_is_set() {
    let read_quota = |quota| serde_json::from_value::<BucketQuota>(quota).unwrap();
    assert!(read_quota(json!({})).is_valid());
    assert!(read_quota(json!({"quota": 4096, "quotatype": "hard"})).is_valid());
    assert!(!read_quota(json!({"quota": 4096})).is_valid());
    assert!(
        serde_json::to_value(BucketQuota::default())
            .unwrap()
            .get("quotatype")
            .is_none()
    );
}

#[test]
fn peer_heal_states_add_progress_and_keep_one_entry_per_disk_and_set() {
    let disk = |endpoint: &str| Disk {
        endpoint: endpoint.into(),
        ..Default::default()
    };
    let set = |id: &str, disks, status: &str, priority: &str, total_objects| SetStatus {
        id: id.into(),
        disks,
        heal_status: status.into(),
        heal_priority: priority.into(),
        total_objects,
        ..Default::default()
    };
    let mut local = BgHealState {
        scanned_items_count: 21,
        offline_endpoints: vec!["node-1".into()],
        heal_disks: vec!["node-2/disk1".into()],
        mrf: [(
            "node-2".into(),
            MRFStatus {
                bytes_healed: 128,
                items_healed: 2,
            },
        )]
        .into(),
        sc_parity: [("STANDARD".into(), 2)].into(),
        sets: vec![set("pool0-set1", vec![disk("node-2/disk1")], "", "", 12)],
    };
    let peer = BgHealState {
        scanned_items_count: 13,
        offline_endpoints: vec!["node-1".into(), "node-4".into()],
        heal_disks: vec!["node-2/disk1".into(), "node-3/disk1".into()],
        mrf: [(
            "node-2".into(),
            MRFStatus {
                bytes_healed: 256,
                items_healed: 3,
            },
        )]
        .into(),
        sc_parity: [("STANDARD".into(), 3), ("REDUCED_REDUNDANCY".into(), 1)].into(),
        sets: vec![
            set("pool0-set0", vec![disk("node-3/disk0")], "finished", "normal", 20),
            set(
                "pool0-set1",
                vec![disk("node-2/disk1"), disk("node-3/disk1")],
                "running",
                "normal",
                4,
            ),
        ],
    };
    let late = BgHealState {
        sets: vec![set("pool0-set1", vec![], "queued", "low", 10)],
        ..Default::default()
    };
    local.merge(&[peer, late]);

    assert_eq!(local.scanned_items_count, 34);
    assert_eq!(local.offline_endpoints, ["node-1", "node-4"]);
    assert_eq!(local.heal_disks, ["node-2/disk1", "node-3/disk1"]);
    assert_eq!(
        local.mrf["node-2"],
        MRFStatus {
            bytes_healed: 384,
            items_healed: 5
        }
    );
    assert_eq!(local.sc_parity["STANDARD"], 2);
    assert_eq!(local.sc_parity["REDUCED_REDUNDANCY"], 1);
    let [first, second] = local.sets.as_slice() else {
        panic!("expected two erasure sets")
    };
    assert_eq!(first.id, "pool0-set0");
    assert_eq!(second.disks, [disk("node-2/disk1"), disk("node-3/disk1")]);
    assert_eq!(second.total_objects, 26);
    assert_eq!(
        (second.heal_status.as_str(), second.heal_priority.as_str()),
        ("running", "normal")
    );
    assert_eq!(
        serde_json::from_value::<BgHealState>(serde_json::to_value(&local).unwrap()).unwrap(),
        local
    );
    let empty = serde_json::to_value(BgHealState::default()).unwrap();
    assert!(empty["offline_nodes"].is_null() && empty["HealDisks"].is_null() && empty["mrf"].is_null());
    assert!(serde_json::from_value::<BgHealState>(json!({"offline_nodes": "node-1"})).is_err());
    assert!(serde_json::from_value::<BgHealState>(json!({"mrf": ["node-1"]})).is_err());
}

#[test]
fn a_heal_report_counts_missing_and_corrupt_drives_independently() {
    let report: HealResultItem = serde_json::from_value(json!({
        "type": "object", "bucket": "reports", "object": "monthly.csv", "parityBlocks": 2,
        "Before": {"drives": [{"state": "missing"}, {"state": "corrupt"}, {"state": "offline"}]},
        "After": {"drives": [{"state": "ok"}, {"state": "ok"}, {"state": "offline"}]}
    }))
    .unwrap();
    assert_eq!(report.type_, HealItemType::from("object"));
    assert_eq!(report.type_, HealItemType::from(String::from("object")));
    assert_eq!(report.type_.string(), "object");
    assert_eq!(report.type_.to_string(), "object");
    assert_eq!(report.get_missing_counts(), (1, 0));
    assert_eq!(report.get_corrupted_counts(), (1, 0));
    let encoded = serde_json::to_value(report).unwrap();
    assert_eq!(encoded["parityBlocks"], 2);
    assert!(encoded.get("dataBlocks").is_none());
}

#[test]
fn heal_requests_accept_normal_and_deep_scans_and_compare_the_scan_parameters() {
    let normal = HealOpts {
        scan_mode: HEAL_NORMAL_SCAN,
        ..Default::default()
    };
    let deep = HealOpts {
        scan_mode: HEAL_DEEP_SCAN,
        ..normal.clone()
    };
    assert!(normal.ensure_valid().is_ok());
    assert!(deep.ensure_valid().is_ok());
    assert!(HealOpts::default().ensure_valid().is_err());
    assert_eq!(deep.scan_mode, HealScanMode::from(2));
    assert_eq!(deep.scan_mode.to_string(), "2");
    assert!(normal.equal(&normal.clone()));
    for changed in [
        HealOpts {
            recursive: true,
            ..normal.clone()
        },
        HealOpts {
            dry_run: true,
            ..normal.clone()
        },
        HealOpts {
            remove: true,
            ..normal.clone()
        },
        deep,
    ] {
        assert!(!normal.equal(&changed));
    }
}
