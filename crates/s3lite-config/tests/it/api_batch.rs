//! `api` and `batch` sub-systems: defaults, KV overrides, env overrides, validation errors.
use crate::common::{clean, env_with};
use s3lite_config::internal::config::{api, batch, KVS};
use s3lite_time::SignedDuration;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, value) in pairs {
        k.set(key, value);
    }
    k
}

fn api_with(pairs: &[(&str, &str)]) -> anyhow::Result<api::Config> {
    api::lookup_config(&with(&api::DEFAULT_KVS, pairs))
}

const SEC: i64 = 1_000_000_000;

#[test]
fn api_defaults() {
    let _e = clean();
    let config = api::lookup_config(&api::DEFAULT_KVS).unwrap();
    assert_eq!(config.requests_max, 0);
    assert_eq!(config.cluster_deadline, SignedDuration(10 * SEC));
    assert_eq!(config.cors_allow_origin, vec!["*"]);
    assert_eq!(config.remote_transport_deadline, SignedDuration(2 * 3600 * SEC));
    assert_eq!(config.list_quorum, "strict");
    assert_eq!(config.replication_priority, "auto");
    assert_eq!((config.replication_max_workers, config.replication_max_l_workers, config.transition_workers), (500, 10, 100));
    assert_eq!(config.stale_uploads_cleanup_interval, SignedDuration(6 * 3600 * SEC));
    assert_eq!(config.stale_uploads_expiry, SignedDuration(24 * 3600 * SEC));
    assert_eq!(config.delete_cleanup_interval, SignedDuration(300 * SEC));
    assert!(config.enable_o_direct && config.root_access && !config.gzip_objects && !config.sync_events);
    assert_eq!(config.object_max_versions, i64::MAX);
}

#[test]
fn api_values_from_the_kvs() {
    let _e = clean();
    let test_api_with = api_with(&[
        ("requests_max", "64"),
        ("cors_allow_origin", "http://a,http://b"),
        ("list_quorum", "reduced"),
        ("replication_priority", "slow"),
        ("replication_max_workers", "12"),
        ("replication_max_lrg_workers", "3"),
        ("transition_workers", "7"),
        ("gzip_objects", "on"),
        ("root_access", "off"),
        ("sync_events", "on"),
        ("cluster_deadline", "45s"),
        ("delete_cleanup_interval", "1m"),
        ("odirect", "off"),
        ("disable_odirect", "on"),
    ])
    .unwrap();
    assert_eq!(test_api_with.requests_max, 64);
    assert_eq!(test_api_with.cors_allow_origin, vec!["http://a", "http://b"]);
    assert_eq!((test_api_with.list_quorum.as_str(), test_api_with.replication_priority.as_str()), ("reduced", "slow"));
    assert_eq!((test_api_with.replication_max_workers, test_api_with.replication_max_l_workers, test_api_with.transition_workers), (12, 3, 7));
    assert!(test_api_with.gzip_objects && !test_api_with.root_access && test_api_with.sync_events);
    assert!(!test_api_with.enable_o_direct, "odirect off and disable_odirect on disables O_DIRECT");
    assert_eq!(test_api_with.cluster_deadline, SignedDuration(45 * SEC));
    assert_eq!(test_api_with.delete_cleanup_interval, SignedDuration(60 * SEC));
}

#[test]
fn api_env_overrides_the_kvs() {
    let _e = env_with(&[
        ("S3LITE_API_REQUESTS_MAX", "8"),
        ("S3LITE_API_CLUSTER_DEADLINE", "3s"),
        ("S3LITE_API_CORS_ALLOW_ORIGIN", "https://x"),
        ("S3LITE_API_OBJECT_MAX_VERSIONS", "5"),
        ("S3LITE_API_STALE_UPLOADS_EXPIRY", "1h"),
        ("S3LITE_API_SYNC_EVENTS", "on"),
        ("S3LITE_API_ROOT_ACCESS", "off"),
        ("S3LITE_API_GZIP_OBJECTS", "on"),
        ("S3LITE_API_ODIRECT", "off"),
        ("S3LITE_API_DISABLE_ODIRECT", "on"),
    ]);
    let config = api::lookup_config(&api::DEFAULT_KVS).unwrap();
    assert_eq!(config.requests_max, 8);
    assert_eq!(config.cluster_deadline, SignedDuration(3 * SEC));
    assert_eq!(config.cors_allow_origin, vec!["https://x"]);
    assert_eq!(config.object_max_versions, 5);
    assert_eq!(config.stale_uploads_expiry, SignedDuration(3600 * SEC));
    assert!(config.sync_events && config.gzip_objects && !config.root_access && !config.enable_o_direct);
}

#[test]
fn api_env_names_follow_the_primary_prefix_with_the_legacy_ones_as_aliases() {
    let mut env = env_with(&[("MINIO_API_REQUESTS_MAX", "8")]);
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 8, "the legacy spelling is read");
    env.set("SILO_API_REQUESTS_MAX", "7");
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 8, "MINIO_ beats SILO_");
    env.set("S3LITE_API_REQUESTS_MAX", "9");
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 9, "the primary spelling wins");
}

#[test]
fn api_legacy_env_names() {
    // the legacy variable is only read when the key has no value in the KVS
    let _e = env_with(&[("S3LITE_DELETE_CLEANUP_INTERVAL", "2m"), ("_S3LITE_OBJECT_MAX_VERSIONS", "11")]);
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().delete_cleanup_interval, SignedDuration(300 * SEC));
    let config = api::lookup_config(&with(&api::DEFAULT_KVS, &[("delete_cleanup_interval", ""), ("object_max_versions", "")])).unwrap();
    assert_eq!(config.delete_cleanup_interval, SignedDuration(120 * SEC));
    assert_eq!(config.object_max_versions, 11);
    drop(_e);
    // the new variable beats the legacy one
    let _e = env_with(&[("S3LITE_API_DELETE_CLEANUP_INTERVAL", "4m"), ("S3LITE_DELETE_CLEANUP_INTERVAL", "2m")]);
    let config = api::lookup_config(&with(&api::DEFAULT_KVS, &[("delete_cleanup_interval", "")])).unwrap();
    assert_eq!(config.delete_cleanup_interval, SignedDuration(240 * SEC));
}

#[test]
fn api_rejects_invalid_values() {
    let _e = clean();
    let cases: &[(&[(&str, &str)], &str)] = &[
        (&[("cors_allow_origin", "http://a,,http://b")], "invalid cors value"),
        (&[("requests_max", "-1")], "invalid API max requests value"),
        (&[("requests_max", "many")], "invalid digit"),
        (&[("cluster_deadline", "soon")], "invalid duration"),
        (&[("remote_transport_deadline", "x")], "invalid duration"),
        (&[("list_quorum", "weird")], "invalid value weird for list_quorum"),
        (&[("replication_priority", "x")], "invalid value x for replication_priority"),
        (&[("replication_max_workers", "0")], "between 1 and 500"),
        (&[("replication_max_workers", "501")], "between 1 and 500"),
        (&[("replication_max_lrg_workers", "11")], "between 1 and 10"),
        (&[("replication_max_lrg_workers", "0")], "between 1 and 10"),
        (&[("transition_workers", "x")], "invalid digit"),
        (&[("delete_cleanup_interval", "x")], "invalid duration"),
        (&[("stale_uploads_cleanup_interval", "x")], "invalid duration"),
        (&[("stale_uploads_expiry", "x")], "invalid duration"),
        (&[("bogus", "x")], "invalid keys (bogus)"),
    ];
    for (pairs, want) in cases {
        let error = api_with(pairs).unwrap_err().to_string();
        assert!(error.contains(want), "{pairs:?}: {error}");
    }
    drop(_e);
    let _e = env_with(&[("S3LITE_API_OBJECT_MAX_VERSIONS", "0")]);
    let error = api::lookup_config(&api::DEFAULT_KVS).unwrap_err().to_string();
    assert!(error.contains("invalid object max versions value: 0"), "{error}");
    drop(_e);
    let _e = env_with(&[("S3LITE_API_OBJECT_MAX_VERSIONS", "lots")]);
    assert!(api::lookup_config(&api::DEFAULT_KVS).is_err());
}

#[test]
fn api_tolerates_retired_keys_and_an_empty_cors_list() {
    let _e = clean();
    api_with(&[("ready_deadline", "1s"), ("requests_deadline", "1s"), ("extend_list_cache_life", "1"), ("replication_workers", "1"), ("replication_failed_workers", "1"), ("expiry_workers", "1"), ("multipart_listing", "on")]).unwrap();
    let test_api_with = api_with(&[("cors_allow_origin", "")]).unwrap();
    assert_eq!(test_api_with.cors_allow_origin, vec!["*"], "an empty list falls back to '*'");
}

#[test]
fn api_config_json() {
    let mut config = api::Config::default();
    config.unmarshal_json(br#"{"requests_max":3,"list_quorum":"auto"}"#).unwrap();
    assert_eq!((config.requests_max, config.list_quorum.as_str()), (3, "auto"));
    assert!(config.unmarshal_json(b"{not json").is_err());
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(json["requests_max"], 3);
    assert_eq!(json["cluster_deadline"], 0, "durations are integer nanoseconds");
}

#[test]
fn api_help_describes_the_documented_keys() {
    // gzip_objects, disable_odirect and replication_max_lrg_workers are not in the help list
    for key in [
        "requests_max", "cluster_deadline", "cors_allow_origin", "remote_transport_deadline", "list_quorum",
        "replication_priority", "replication_max_workers", "transition_workers", "stale_uploads_expiry",
        "stale_uploads_cleanup_interval", "delete_cleanup_interval", "odirect", "root_access", "sync_events",
        "object_max_versions",
    ] {
        assert!(api::HELP.lookup(key).1, "no help for {key}");
    }
    assert!(!api::HELP.lookup("gzip_objects").1);
}

fn batch_with(pairs: &[(&str, &str)]) -> anyhow::Result<batch::Config> {
    batch::lookup_config(&with(&batch::DEFAULT_KVS, pairs))
}

#[test]
fn batch_defaults_values_and_env() {
    let _e = clean();
    let config = batch::lookup_config(&batch::DEFAULT_KVS).unwrap();
    assert_eq!(config.replication_wait(), Duration::ZERO);
    assert_eq!(config.key_rotation_wait(), Duration::ZERO);
    assert_eq!(config.expiration_wait(), Duration::ZERO);
    let config = batch_with(&[("replication_workers_wait", "250ms"), ("keyrotation_workers_wait", "2s"), ("expiration_workers_wait", "1m")]).unwrap();
    assert_eq!(config.replication_wait(), Duration::from_millis(250));
    assert_eq!(config.key_rotation_wait(), Duration::from_secs(2));
    assert_eq!(config.expiration_wait(), Duration::from_secs(60));
    drop(_e);
    let _e = env_with(&[("S3LITE_BATCH_REPLICATION_WORKERS_WAIT", "5s")]);
    assert_eq!(batch::lookup_config(&batch::DEFAULT_KVS).unwrap().replication_wait(), Duration::from_secs(5));
}

#[test]
fn batch_rejects_negative_and_bad_waits() {
    let _e = clean();
    let cases = [
        ("replication_workers_wait", "-1s", "Invalid"),
        ("keyrotation_workers_wait", "-1s", "Invalid"),
        ("expiration_workers_wait", "-1s", "Invalid"),
        ("replication_workers_wait", "later", "invalid duration"),
        ("keyrotation_workers_wait", "later", "invalid duration"),
        ("expiration_workers_wait", "later", "invalid duration"),
        ("nope", "1s", "invalid keys"),
    ];
    for (k, value, want) in cases {
        let error = batch_with(&[(k, value)]).unwrap_err().to_string();
        assert!(error.contains(want), "{k}={value}: {error}");
    }
}

#[test]
fn batch_update_clone_and_json() {
    let mut config = batch::Config::default();
    config.update(batch::Config {
        replication_workers_wait: Duration::from_secs(1),
        key_rotation_workers_wait: Duration::from_secs(2),
        expiration_workers_wait: Duration::from_secs(3),
    });
    let copy = config.duplicate();
    assert_eq!(copy.replication_wait(), Duration::from_secs(1));
    assert_eq!(copy.key_rotation_wait(), Duration::from_secs(2));
    assert_eq!(copy.expiration_wait(), Duration::from_secs(3));
    let json = serde_json::to_value(&config).unwrap();
    assert!(json.get("replicationWorkersWait").is_some());
    assert!(batch::HELP.lookup("replication_workers_wait").1);
}
