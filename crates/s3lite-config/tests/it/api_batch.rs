//! `api` and `batch` sub-systems: defaults, KV overrides, env overrides, validation errors.
use crate::common::{clean, env_with};
use s3lite_config::internal::config::{api, batch, KVS};
use s3lite_time::SignedDuration;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, v) in pairs {
        k.set(key, v);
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
    let c = api::lookup_config(&api::DEFAULT_KVS).unwrap();
    assert_eq!(c.requests_max, 0);
    assert_eq!(c.cluster_deadline, SignedDuration(10 * SEC));
    assert_eq!(c.cors_allow_origin, vec!["*"]);
    assert_eq!(c.remote_transport_deadline, SignedDuration(2 * 3600 * SEC));
    assert_eq!(c.list_quorum, "strict");
    assert_eq!(c.replication_priority, "auto");
    assert_eq!((c.replication_max_workers, c.replication_max_l_workers, c.transition_workers), (500, 10, 100));
    assert_eq!(c.stale_uploads_cleanup_interval, SignedDuration(6 * 3600 * SEC));
    assert_eq!(c.stale_uploads_expiry, SignedDuration(24 * 3600 * SEC));
    assert_eq!(c.delete_cleanup_interval, SignedDuration(300 * SEC));
    assert!(c.enable_o_direct && c.root_access && !c.gzip_objects && !c.sync_events);
    assert_eq!(c.object_max_versions, i64::MAX);
}

#[test]
fn api_values_from_the_kvs() {
    let _e = clean();
    let c = api_with(&[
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
    assert_eq!(c.requests_max, 64);
    assert_eq!(c.cors_allow_origin, vec!["http://a", "http://b"]);
    assert_eq!((c.list_quorum.as_str(), c.replication_priority.as_str()), ("reduced", "slow"));
    assert_eq!((c.replication_max_workers, c.replication_max_l_workers, c.transition_workers), (12, 3, 7));
    assert!(c.gzip_objects && !c.root_access && c.sync_events);
    assert!(!c.enable_o_direct, "odirect off and disable_odirect on disables O_DIRECT");
    assert_eq!(c.cluster_deadline, SignedDuration(45 * SEC));
    assert_eq!(c.delete_cleanup_interval, SignedDuration(60 * SEC));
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
    let c = api::lookup_config(&api::DEFAULT_KVS).unwrap();
    assert_eq!(c.requests_max, 8);
    assert_eq!(c.cluster_deadline, SignedDuration(3 * SEC));
    assert_eq!(c.cors_allow_origin, vec!["https://x"]);
    assert_eq!(c.object_max_versions, 5);
    assert_eq!(c.stale_uploads_expiry, SignedDuration(3600 * SEC));
    assert!(c.sync_events && c.gzip_objects && !c.root_access && !c.enable_o_direct);
}

#[test]
fn api_env_names_follow_the_primary_prefix_with_the_legacy_ones_as_aliases() {
    let mut e = env_with(&[("MINIO_API_REQUESTS_MAX", "8")]);
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 8, "the legacy spelling is read");
    e.set("SILO_API_REQUESTS_MAX", "7");
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 8, "MINIO_ beats SILO_");
    e.set("S3LITE_API_REQUESTS_MAX", "9");
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().requests_max, 9, "the primary spelling wins");
}

#[test]
fn api_legacy_env_names() {
    // the legacy variable is only read when the key has no value in the KVS
    let _e = env_with(&[("S3LITE_DELETE_CLEANUP_INTERVAL", "2m"), ("_S3LITE_OBJECT_MAX_VERSIONS", "11")]);
    assert_eq!(api::lookup_config(&api::DEFAULT_KVS).unwrap().delete_cleanup_interval, SignedDuration(300 * SEC));
    let c = api::lookup_config(&with(&api::DEFAULT_KVS, &[("delete_cleanup_interval", ""), ("object_max_versions", "")])).unwrap();
    assert_eq!(c.delete_cleanup_interval, SignedDuration(120 * SEC));
    assert_eq!(c.object_max_versions, 11);
    drop(_e);
    // the new variable beats the legacy one
    let _e = env_with(&[("S3LITE_API_DELETE_CLEANUP_INTERVAL", "4m"), ("S3LITE_DELETE_CLEANUP_INTERVAL", "2m")]);
    let c = api::lookup_config(&with(&api::DEFAULT_KVS, &[("delete_cleanup_interval", "")])).unwrap();
    assert_eq!(c.delete_cleanup_interval, SignedDuration(240 * SEC));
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
        (&[("replication_max_workers", "many")], "invalid digit"),
        (&[("replication_max_lrg_workers", "many")], "invalid digit"),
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
    let c = api_with(&[("cors_allow_origin", "")]).unwrap();
    assert_eq!(c.cors_allow_origin, vec!["*"], "an empty list falls back to '*'");
}

#[test]
fn api_config_json() {
    let c: api::Config = serde_json::from_str(r#"{"requests_max":3,"list_quorum":"auto"}"#).unwrap();
    assert_eq!((c.requests_max, c.list_quorum.as_str()), (3, "auto"));
    assert!(serde_json::from_str::<api::Config>("{not json").is_err());
    let json = serde_json::to_value(&c).unwrap();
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
    let c = batch::lookup_config(&batch::DEFAULT_KVS).unwrap();
    assert_eq!(c.replication_wait(), Duration::ZERO);
    assert_eq!(c.key_rotation_wait(), Duration::ZERO);
    assert_eq!(c.expiration_wait(), Duration::ZERO);
    let c = batch_with(&[("replication_workers_wait", "250ms"), ("keyrotation_workers_wait", "2s"), ("expiration_workers_wait", "1m")]).unwrap();
    assert_eq!(c.replication_wait(), Duration::from_millis(250));
    assert_eq!(c.key_rotation_wait(), Duration::from_secs(2));
    assert_eq!(c.expiration_wait(), Duration::from_secs(60));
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
    for (k, v, want) in cases {
        let error = batch_with(&[(k, v)]).unwrap_err().to_string();
        assert!(error.contains(want), "{k}={v}: {error}");
    }
}

#[test]
fn batch_update_clone_and_json() {
    let mut c = batch::Config::default();
    c.update(batch::Config {
        replication_workers_wait: Duration::from_secs(1),
        key_rotation_workers_wait: Duration::from_secs(2),
        expiration_workers_wait: Duration::from_secs(3),
    });
    let copy = c.duplicate();
    assert_eq!(copy.replication_wait(), Duration::from_secs(1));
    assert_eq!(copy.key_rotation_wait(), Duration::from_secs(2));
    assert_eq!(copy.expiration_wait(), Duration::from_secs(3));
    let json = serde_json::to_value(&c).unwrap();
    assert!(json.get("replicationWorkersWait").is_some());
    assert!(batch::HELP.lookup("replication_workers_wait").1);
}
