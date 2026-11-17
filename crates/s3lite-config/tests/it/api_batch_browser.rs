//! `api`, `batch` and `browser` sub-systems: defaults, KV overrides, env overrides, validation errors.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{api, batch, browser, KVS};
use s3lite_time::SignedDuration;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, v) in pairs {
        k.Set(key, v);
    }
    k
}

fn api_with(pairs: &[(&str, &str)]) -> anyhow::Result<api::Config> {
    api::LookupConfig(&with(&api::DefaultKVS, pairs))
}

const SEC: i64 = 1_000_000_000;

#[test]
fn api_defaults() {
    let _e = clean();
    let c = api::LookupConfig(&api::DefaultKVS).unwrap();
    assert_eq!(c.RequestsMax, 0);
    assert_eq!(c.ClusterDeadline, SignedDuration(10 * SEC));
    assert_eq!(c.CorsAllowOrigin, vec!["*"]);
    assert_eq!(c.RemoteTransportDeadline, SignedDuration(2 * 3600 * SEC));
    assert_eq!(c.ListQuorum, "strict");
    assert_eq!(c.ReplicationPriority, "auto");
    assert_eq!((c.ReplicationMaxWorkers, c.ReplicationMaxLWorkers, c.TransitionWorkers), (500, 10, 100));
    assert_eq!(c.StaleUploadsCleanupInterval, SignedDuration(6 * 3600 * SEC));
    assert_eq!(c.StaleUploadsExpiry, SignedDuration(24 * 3600 * SEC));
    assert_eq!(c.DeleteCleanupInterval, SignedDuration(300 * SEC));
    assert!(c.EnableODirect && c.RootAccess && !c.GzipObjects && !c.SyncEvents);
    assert_eq!(c.ObjectMaxVersions, i64::MAX);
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
    assert_eq!(c.RequestsMax, 64);
    assert_eq!(c.CorsAllowOrigin, vec!["http://a", "http://b"]);
    assert_eq!((c.ListQuorum.as_str(), c.ReplicationPriority.as_str()), ("reduced", "slow"));
    assert_eq!((c.ReplicationMaxWorkers, c.ReplicationMaxLWorkers, c.TransitionWorkers), (12, 3, 7));
    assert!(c.GzipObjects && !c.RootAccess && c.SyncEvents);
    assert!(!c.EnableODirect, "odirect off and disable_odirect on disables O_DIRECT");
    assert_eq!(c.ClusterDeadline, SignedDuration(45 * SEC));
    assert_eq!(c.DeleteCleanupInterval, SignedDuration(60 * SEC));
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
    let c = api::LookupConfig(&api::DefaultKVS).unwrap();
    assert_eq!(c.RequestsMax, 8);
    assert_eq!(c.ClusterDeadline, SignedDuration(3 * SEC));
    assert_eq!(c.CorsAllowOrigin, vec!["https://x"]);
    assert_eq!(c.ObjectMaxVersions, 5);
    assert_eq!(c.StaleUploadsExpiry, SignedDuration(3600 * SEC));
    assert!(c.SyncEvents && c.GzipObjects && !c.RootAccess && !c.EnableODirect);
}

#[test]
fn api_env_names_follow_the_primary_prefix_with_the_legacy_ones_as_aliases() {
    let mut e = env_with(&[("MINIO_API_REQUESTS_MAX", "8")]);
    assert_eq!(api::LookupConfig(&api::DefaultKVS).unwrap().RequestsMax, 8, "the legacy spelling is read");
    e.set("SILO_API_REQUESTS_MAX", "7");
    assert_eq!(api::LookupConfig(&api::DefaultKVS).unwrap().RequestsMax, 8, "MINIO_ beats SILO_");
    e.set("S3LITE_API_REQUESTS_MAX", "9");
    assert_eq!(api::LookupConfig(&api::DefaultKVS).unwrap().RequestsMax, 9, "the primary spelling wins");
}

#[test]
fn api_legacy_env_names() {
    // the legacy variable is only read when the key has no value in the KVS
    let _e = env_with(&[("S3LITE_DELETE_CLEANUP_INTERVAL", "2m"), ("_S3LITE_OBJECT_MAX_VERSIONS", "11")]);
    assert_eq!(api::LookupConfig(&api::DefaultKVS).unwrap().DeleteCleanupInterval, SignedDuration(300 * SEC));
    let c = api::LookupConfig(&with(&api::DefaultKVS, &[("delete_cleanup_interval", ""), ("object_max_versions", "")])).unwrap();
    assert_eq!(c.DeleteCleanupInterval, SignedDuration(120 * SEC));
    assert_eq!(c.ObjectMaxVersions, 11);
    drop(_e);
    // the new variable beats the legacy one
    let _e = env_with(&[("S3LITE_API_DELETE_CLEANUP_INTERVAL", "4m"), ("S3LITE_DELETE_CLEANUP_INTERVAL", "2m")]);
    let c = api::LookupConfig(&with(&api::DefaultKVS, &[("delete_cleanup_interval", "")])).unwrap();
    assert_eq!(c.DeleteCleanupInterval, SignedDuration(240 * SEC));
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
        let err = api_with(pairs).unwrap_err().to_string();
        assert!(err.contains(want), "{pairs:?}: {err}");
    }
    drop(_e);
    let _e = env_with(&[("S3LITE_API_OBJECT_MAX_VERSIONS", "0")]);
    let err = api::LookupConfig(&api::DefaultKVS).unwrap_err().to_string();
    assert!(err.contains("invalid object max versions value: 0"), "{err}");
    drop(_e);
    let _e = env_with(&[("S3LITE_API_OBJECT_MAX_VERSIONS", "lots")]);
    assert!(api::LookupConfig(&api::DefaultKVS).is_err());
}

#[test]
fn api_tolerates_retired_keys_and_an_empty_cors_list() {
    let _e = clean();
    api_with(&[("ready_deadline", "1s"), ("requests_deadline", "1s"), ("extend_list_cache_life", "1"), ("replication_workers", "1"), ("replication_failed_workers", "1"), ("expiry_workers", "1"), ("multipart_listing", "on")]).unwrap();
    let c = api_with(&[("cors_allow_origin", "")]).unwrap();
    assert_eq!(c.CorsAllowOrigin, vec!["*"], "an empty list falls back to '*'");
}

#[test]
fn api_config_json() {
    let mut c = api::Config::default();
    c.UnmarshalJSON(br#"{"requests_max":3,"list_quorum":"auto"}"#).unwrap();
    assert_eq!((c.RequestsMax, c.ListQuorum.as_str()), (3, "auto"));
    assert!(c.UnmarshalJSON(b"{not json").is_err());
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
        assert!(api::Help.Lookup(key).1, "no help for {key}");
    }
    assert!(!api::Help.Lookup("gzip_objects").1);
}

fn batch_with(pairs: &[(&str, &str)]) -> anyhow::Result<batch::Config> {
    batch::LookupConfig(&with(&batch::DefaultKVS, pairs))
}

#[test]
fn batch_defaults_values_and_env() {
    let _e = clean();
    let c = batch::LookupConfig(&batch::DefaultKVS).unwrap();
    assert_eq!(c.ReplicationWait(), Duration::ZERO);
    assert_eq!(c.KeyRotationWait(), Duration::ZERO);
    assert_eq!(c.ExpirationWait(), Duration::ZERO);
    let c = batch_with(&[("replication_workers_wait", "250ms"), ("keyrotation_workers_wait", "2s"), ("expiration_workers_wait", "1m")]).unwrap();
    assert_eq!(c.ReplicationWait(), Duration::from_millis(250));
    assert_eq!(c.KeyRotationWait(), Duration::from_secs(2));
    assert_eq!(c.ExpirationWait(), Duration::from_secs(60));
    drop(_e);
    let _e = env_with(&[("S3LITE_BATCH_REPLICATION_WORKERS_WAIT", "5s")]);
    assert_eq!(batch::LookupConfig(&batch::DefaultKVS).unwrap().ReplicationWait(), Duration::from_secs(5));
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
        let err = batch_with(&[(k, v)]).unwrap_err().to_string();
        assert!(err.contains(want), "{k}={v}: {err}");
    }
}

#[test]
fn batch_update_clone_and_json() {
    let mut c = batch::Config::default();
    c.Update(batch::Config {
        ReplicationWorkersWait: Duration::from_secs(1),
        KeyRotationWorkersWait: Duration::from_secs(2),
        ExpirationWorkersWait: Duration::from_secs(3),
    });
    let copy = c.Clone();
    assert_eq!(copy.ReplicationWait(), Duration::from_secs(1));
    assert_eq!(copy.KeyRotationWait(), Duration::from_secs(2));
    assert_eq!(copy.ExpirationWait(), Duration::from_secs(3));
    let json = serde_json::to_value(&c).unwrap();
    assert!(json.get("replicationWorkersWait").is_some());
    assert!(batch::Help.Lookup("replication_workers_wait").1);
}

fn browser_with(pairs: &[(&str, &str)]) -> anyhow::Result<browser::Config> {
    browser::LookupConfig(&with(&browser::DefaultKVS, pairs))
}

#[test]
fn browser_defaults_values_and_env() {
    let _e = clean();
    let c = browser::LookupConfig(&browser::DefaultKVS).unwrap();
    assert_eq!(c.GetHSTSSeconds(), 0);
    assert_eq!(c.GetReferPolicy(), "strict-origin-when-cross-origin");
    assert!(c.GetCSPolicy().contains("default-src"), "{}", c.GetCSPolicy());
    assert_eq!(c.IsHSTSIncludeSubdomains(), "off", "HSTS directives need a non-zero max-age");
    assert_eq!(c.IsHSTSPreload(), "off");
    let c = browser_with(&[("hsts_seconds", "31536000"), ("hsts_include_subdomains", "on"), ("hsts_preload", "on"), ("referrer_policy", "no-referrer"), ("csp_policy", "default-src 'none'")]).unwrap();
    assert_eq!(c.GetHSTSSeconds(), 31_536_000);
    assert_eq!((c.IsHSTSIncludeSubdomains().as_str(), c.IsHSTSPreload().as_str()), ("on", "on"));
    assert_eq!((c.GetReferPolicy().as_str(), c.GetCSPolicy().as_str()), ("no-referrer", "default-src 'none'"));
    drop(_e);
    let _e = env_with(&[("S3LITE_BROWSER_HSTS_SECONDS", "60"), ("S3LITE_BROWSER_REFERRER_POLICY", "origin"), ("S3LITE_BROWSER_CONTENT_SECURITY_POLICY", "x")]);
    let c = browser::LookupConfig(&browser::DefaultKVS).unwrap();
    assert_eq!((c.HSTSSeconds, c.ReferrerPolicy.as_str(), c.CSPPolicy.as_str()), (60, "origin", "x"));
}

#[test]
fn browser_accepts_every_referrer_policy_and_rejects_others() {
    let _e = clean();
    for p in ["no-referrer", "no-referrer-when-downgrade", "origin", "origin-when-cross-origin", "same-origin", "strict-origin", "strict-origin-when-cross-origin", "unsafe-url"] {
        assert_eq!(browser_with(&[("referrer_policy", p)]).unwrap().ReferrerPolicy, p);
    }
    let err = browser_with(&[("referrer_policy", "whatever")]).unwrap_err().to_string();
    assert!(err.contains("invalid value whatever for referrer_policy"), "{err}");
    assert!(browser_with(&[("hsts_seconds", "x")]).is_err());
    assert!(browser_with(&[("bogus", "x")]).is_err());
}

#[test]
fn browser_update_replaces_all_fields() {
    let mut c = browser::Config::default();
    c.Update(browser::Config { CSPPolicy: "p".into(), HSTSSeconds: 5, HSTSIncludeSubdomains: true, HSTSPreload: true, ReferrerPolicy: "origin".into() });
    assert_eq!((c.GetCSPolicy().as_str(), c.GetHSTSSeconds(), c.GetReferPolicy().as_str()), ("p", 5, "origin"));
    assert_eq!(c.IsHSTSPreload(), "on");
    assert_eq!(kvs(&[]).len(), 0);
    assert!(browser::Help.Lookup("hsts_seconds").1);
    let json = serde_json::to_value(&c).unwrap();
    assert_eq!(json["hsts_seconds"], 5);
}
