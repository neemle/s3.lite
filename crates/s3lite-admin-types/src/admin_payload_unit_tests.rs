use super::*;
use base64::Engine as _;
use serde_json::json;
use std::time::Duration;

#[test]
fn account_details_embed_the_policy_and_distinguish_an_unrequested_prefix_report() {
    let report: AccountInfo = serde_json::from_value(json!({
        "AccountName": "reader",
        "Policy": {"Version": "2012-10-17", "Statement": []},
        "Buckets": [
            {"name": "reports", "access": {"read": true}, "prefixUsage": {"2026/": 1024}},
            {"name": "archive", "access": {"read": true}, "prefixUsage": null}
        ]
    }))
    .unwrap();
    assert_eq!(report.buckets[0].prefix_usage["2026/"], 1024);
    assert!(report.buckets[1].prefix_usage.is_empty());
    assert!(report.buckets[0].access.read);
    let wire = serde_json::to_value(report).unwrap();
    assert_eq!(wire["Policy"]["Version"], "2012-10-17");
    assert_eq!(wire["Buckets"][0]["prefixUsage"]["2026/"], 1024);
    assert!(wire["Buckets"][1]["prefixUsage"].is_null());
    assert!(serde_json::to_value(AccountInfo::default()).unwrap()["Policy"].is_null());
    assert!(serde_json::from_value::<BucketAccessInfo>(json!({"prefixUsage": [1024]})).is_err());
    let valid_peer_reply = r#"{"bucket":"reports","policy":{"Version":"2012-10-17","Statement":[]}}"#;
    let peer: SRBucketInfo = serde_json::from_str(valid_peer_reply).unwrap();
    let policy: serde_json::Value = serde_json::from_slice(&peer.policy).unwrap();
    assert_eq!(policy, json!({"Version": "2012-10-17", "Statement": []}));
    let peer: SRBucketInfo = serde_json::from_str(r#"{"bucket":"reports","policy":null}"#).unwrap();
    assert_eq!(peer.bucket, "reports");
    assert!(peer.policy.is_empty());
    let interrupted_peer_reply = &valid_peer_reply[..valid_peer_reply.len() - 3];
    assert!(
        serde_json::from_str::<SRBucketInfo>(interrupted_peer_reply)
            .unwrap_err()
            .is_eof()
    );
}

#[test]
fn a_tier_credential_edit_decodes_the_service_document_and_reports_invalid_base64() {
    let document = br#"{"type":"service_account","project_id":"archive"}"#;
    let base64 = base64::engine::general_purpose::STANDARD.encode(document);
    let creds: TierCreds = serde_json::from_value(json!({"creds": base64})).unwrap();
    assert_eq!(creds.creds_json, document);
    assert_eq!(serde_json::to_value(&creds).unwrap()["creds"], base64);
    assert!(
        serde_json::from_value::<TierCreds>(json!({"creds": null}))
            .unwrap()
            .creds_json
            .is_empty()
    );
    assert!(serde_json::from_value::<TierCreds>(json!({"creds": "invalid*base64"})).is_err());
    assert!(serde_json::from_value::<TierCreds>(json!({"creds": {"project_id": "archive"}})).is_err());

    let mut tier = TierGCS {
        creds: base64::engine::general_purpose::URL_SAFE.encode(document),
        ..Default::default()
    };
    assert_eq!(tier.get_credential_json().unwrap(), document);
    tier.creds = "invalid*base64".into();
    assert!(tier.get_credential_json().is_err());
}

#[test]
fn intersite_network_results_use_integer_nanoseconds() {
    let result: SiteNetPerfNodeResult = serde_json::from_value(json!({
        "txTotalDuration": 3_000_000_001_i64, "rxTotalDuration": 2_000_000_003_i64
    }))
    .unwrap();
    assert_eq!(result.tx_total_duration, Duration::from_nanos(3_000_000_001));
    assert_eq!(result.rx_total_duration, Duration::from_nanos(2_000_000_003));
    let wire = serde_json::to_value(result).unwrap();
    assert_eq!(wire["txTotalDuration"], 3_000_000_001_i64);
    assert_eq!(wire["rxTotalDuration"], 2_000_000_003_i64);
    assert!(serde_json::from_value::<SiteNetPerfNodeResult>(json!({"txTotalDuration": "3s"})).is_err());
}

#[test]
fn a_site_status_query_resolves_resource_names_and_optional_sync_status() {
    for (name, expected) in [
        ("bucket", SR_BUCKET_ENTITY),
        ("user", SR_USER_ENTITY),
        ("group", SR_GROUP_ENTITY),
        ("policy", SR_POLICY_ENTITY),
        ("ilm-expiry-rule", SRILM_EXPIRY_RULE_ENTITY),
    ] {
        assert_eq!(get_sr_entity_type(name), expected);
    }
    assert_eq!(get_sr_entity_type(""), SREntityType::default());
    assert!(SyncStatus::default().empty());
    assert!(!SYNC_ENABLED.empty());
    assert_eq!(SiteResyncOp::from_static("start"), SITE_RESYNC_START);
}

#[test]
fn replication_metrics_keep_fractional_averages_and_large_queue_sizes() {
    let workers = WorkerStat {
        curr: 3,
        avg: 2.5,
        max: 4,
    };
    assert_eq!(
        serde_json::to_string(&workers).unwrap(),
        r#"{"curr":3,"avg":2.5,"max":4}"#
    );
    assert_eq!(
        serde_json::to_string(&WorkerStat { avg: 2.0, ..workers }).unwrap(),
        r#"{"curr":3,"avg":2,"max":4}"#
    );
    let queue = QStat {
        count: 1.25,
        bytes: 1_024_000_000_000_000.0,
    };
    let encoded = serde_json::to_value(queue).unwrap();
    assert_eq!(encoded["count"], 1.25);
    assert_eq!(encoded["bytes"], 1_024_000_000_000_000.0);
}

#[test]
fn a_speedtest_progress_reply_rejects_an_invalid_servers_list() {
    let report = serde_json::from_value::<SpeedTestStats>(json!({"servers": null})).unwrap();
    assert!(report.servers.is_empty());
    assert!(serde_json::from_value::<SpeedTestStats>(json!({"servers": {"server1": "complete"}})).is_err());
    assert!(serde_json::from_value::<ListBatchJobsResult>(json!({"jobs": "complete"})).is_err());
}

#[test]
fn idp_configuration_type_feedback_names_the_two_supported_types() {
    assert!(VALID_IDP_CONFIG_TYPES.includes(OPENID_IDP_CFG));
    assert!(VALID_IDP_CONFIG_TYPES.includes(LDAPIDP_CFG));
    assert!(!VALID_IDP_CONFIG_TYPES.includes(BUILTIN_PROVIDER));
    let error_detail = VALID_IDP_CONFIG_TYPES.to_string();
    assert!(error_detail.contains("ldap") && error_detail.contains("openid"));
}

#[test]
fn a_legacy_padded_bucket_policy_currently_emits_a_null_value_pending_dos_188() {
    let policy = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"}]}"#;
    let legacy_policy = [b"\x0c".as_slice(), policy, b"\x0b".as_slice()].concat();
    let report = crate::site_replication::SRBucketInfo {
        bucket: "reports".into(),
        policy: legacy_policy,
        ..Default::default()
    };
    let wire = serde_json::to_value(&report).unwrap();
    assert_eq!(wire["bucket"], "reports");
    assert_eq!(wire.get("policy"), Some(&serde_json::Value::Null));

    let canonical = crate::site_replication::SRBucketInfo {
        policy: policy.to_vec(),
        ..report
    };
    let wire = serde_json::to_value(canonical).unwrap();
    assert_eq!(wire["policy"]["Statement"][0]["Action"], "s3:GetObject");
}
