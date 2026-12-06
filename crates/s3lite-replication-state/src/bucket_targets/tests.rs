//! The liveness of the endpoints of the remote targets, the matching of a peer site to its target and the reading of the stored
//! target configuration.
use super::*;
use crate::*;
use crate::admin_types;
use crate::cmd::AppState;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::sync::atomic::{AtomicU16, Ordering};

fn target(endpoint: &str, bucket: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget {
        source_bucket: "src".to_string(),
        endpoint: endpoint.to_string(),
        target_bucket: bucket.to_string(),
        type_: admin_types::REPLICATION_SERVICE,
        arn: format!("arn:s3lite:replication::{endpoint}:{bucket}"),
        ..Default::default()
    }
}

fn system(ctx: &Ctx) -> (&'static AppState, Arc<BucketTargetSys>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    (app, new_bucket_target_sys(ctx.clone(), app))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_of_the_targets_are_probed_and_the_time_they_were_down_adds_up() {
    let ctx = Ctx::background().child();
    let (_app, sys) = system(&ctx);
    let status = Arc::new(AtomicU16::new(200));
    let answer = status.clone();
    let remote = Fake::start(move |_| Resp::new(answer.load(Ordering::SeqCst))).await;
    sys.targets_map.lock().insert("src".to_string(), vec![target(&remote.host(), "dst"), target("127.0.0.1:1", "dst")]);

    sys.check_endpoints(&ctx).await;
    assert!(sys.health_stats().is_empty(), "nothing is probed before the endpoints are known");
    sys.reload_health_checkers(&ctx);
    let known = sys.health_stats();
    assert_eq!(known.len(), 2);
    assert!(known.values().all(|health| health.online), "every endpoint is online until a probe says otherwise");

    sys.check_endpoints(&ctx).await;
    let probed = sys.health_stats();
    assert!(probed[&remote.host()].online && !probed["127.0.0.1:1"].online);
    assert!(probed["127.0.0.1:1"].last_online.is_zero(), "it was never seen online");
    let seen_online = probed[&remote.host()].last_online;

    status.store(503, Ordering::SeqCst);
    sys.check_endpoints(&ctx).await;
    let down = sys.health_stats();
    assert!(!down[&remote.host()].online);
    assert_eq!(down[&remote.host()].last_online, seen_online, "the last time it was online is kept");
    status.store(200, Ordering::SeqCst);
    sys.check_endpoints(&ctx).await;
    let back = sys.health_stats();
    assert!(back[&remote.host()].online && back[&remote.host()].offline_duration > Duration::ZERO, "the time it was down is kept");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_listed_targets_tell_their_endpoints_online_and_a_rebuilt_map_keeps_what_is_known() {
    let ctx = Ctx::background().child();
    let (_app, sys) = system(&ctx);
    let remote = Fake::start(|_| Resp::new(200)).await;
    sys.targets_map.lock().insert("src".to_string(), vec![target(&remote.host(), "dst"), target("127.0.0.1:1", "dst")]);
    sys.reload_health_checkers(&ctx);
    sys.check_endpoints(&ctx).await;

    let listed = sys.list_targets(&ctx, "src", "replication");
    assert!(listed.iter().find(|listed| listed.endpoint == remote.host()).unwrap().online);
    assert!(!listed.iter().find(|listed| listed.endpoint == "127.0.0.1:1").unwrap().online);

    // a rebuilt map keeps what is known about the endpoints that remain
    sys.targets_map.lock().insert("src".to_string(), vec![target(&remote.host(), "dst")]);
    let before = sys.health_stats()[&remote.host()].last_hc_at;
    sys.reload_health_checkers(&ctx);
    let rebuilt = sys.health_stats();
    assert_eq!(rebuilt.len(), 1);
    assert_eq!(rebuilt[&remote.host()].last_hc_at, before);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endpoint_is_online_until_it_is_marked_offline_and_the_heartbeat_probes_it() {
    let ctx = Ctx::background().child();
    let (_app, sys) = system(&ctx);
    let remote = Fake::start(|_| Resp::ok()).await;
    let endpoint = url::Url::parse(&format!("http://{}", remote.host())).unwrap();

    assert!(!sys.is_offline(&endpoint), "an endpoint nobody has probed is online");
    for _ in 0..100 {
        if !sys.health_stats().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sys.health_stats().contains_key(&remote.host()), "it is now known");
    sys.mark_offline(&endpoint);
    assert!(sys.is_offline(&endpoint));
    sys.mark_offline(&url::Url::parse("http://unknown.example:9000").unwrap());

    // the heartbeat probes the known endpoints by itself every few seconds and finds this one alive
    tokio::time::sleep(DEFAULT_HEALTH_CHECK_DURATION + Duration::from_secs(1)).await;
    assert!(!sys.is_offline(&endpoint), "the probe found the endpoint alive again");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_target_of_a_peer_site_is_the_one_for_its_endpoint_and_bucket() {
    let ctx = Ctx::background().child();
    let (_app, sys) = system(&ctx);
    let mut secure = target("peer.example:9000", "bkt");
    secure.source_bucket = "bkt".to_string();
    secure.secure = true;
    sys.targets_map.lock().insert("bkt".to_string(), vec![target("other.example:9000", "bkt"), secure.clone()]);
    let peer = |endpoint: &str| admin_types::PeerInfo { endpoint: endpoint.to_string(), ..Default::default() };

    assert_eq!(sys.get_remote_arn_for_peer("bkt", &peer("https://peer.example:9000")), secure.arn);
    assert_eq!(sys.get_remote_arn_for_peer("bkt", &peer("http://peer.example:9000")), "", "the scheme differs");
    assert_eq!(sys.get_remote_arn_for_peer("bkt", &peer("https://elsewhere.example:9000")), "");
    assert_eq!(sys.get_remote_arn_for_peer("bkt", &peer("not a url")), "");
    assert_eq!(sys.get_remote_arn_for_peer("no-such-bucket", &peer("https://peer.example:9000")), "");
    assert!(generate_arn(&secure, "").contains("bkt"));
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stored_target_configuration_is_parsed_when_there_is_one() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let targets = admin_types::BucketTargets { targets: vec![target("remote.example:9000", "dst")] };
    let stored = serde_json::to_vec(&targets).unwrap();

    assert!(parse_bucket_target_config(app.host_ports(), "bkt", &[], &[]).await.unwrap().is_none(), "nothing stored");
    let parsed = parse_bucket_target_config(app.host_ports(), "bkt", &stored, &[]).await.unwrap().expect("the targets");
    assert_eq!(parsed.targets.len(), 1);
    assert_eq!(parsed.targets[0].target_bucket, "dst");
    assert!(parse_bucket_target_config(app.host_ports(), "bkt", &stored, b"{}").await.unwrap().is_some(), "metadata that says nothing about encryption");
    assert!(parse_bucket_target_config(app.host_ports(), "bkt", &stored, b"not json").await.is_err());
    assert!(parse_bucket_target_config(app.host_ports(), "bkt", b"not json", &[]).await.is_err());
    let sealed = br#"{"X-Minio-Internal-Server-Side-Encryption-S3-Sealed-Key":"x","X-Minio-Internal-Server-Side-Encryption-Seal-Algorithm":"DAREv2-HMAC-SHA256","X-Minio-Internal-Server-Side-Encryption-Iv":"x","X-Minio-Internal-Server-Side-Encryption-S3-Kms-Key-Id":"k","X-Minio-Internal-Server-Side-Encryption-S3-Kms-Sealed-Key":"x"}"#;
    assert!(parse_bucket_target_config(app.host_ports(), "bkt", &stored, sealed).await.is_err(), "sealed by a KMS that is not there");
}

#[test]
fn the_host_of_an_endpoint_has_its_port_when_it_names_one_and_is_empty_when_it_has_no_host() {
    assert_eq!(url_host(&url::Url::parse("http://node:9000/path").unwrap()), "node:9000");
    assert_eq!(url_host(&url::Url::parse("https://node/path").unwrap()), "node");
    assert_eq!(url_host(&url::Url::parse("mailto:someone@example.org").unwrap()), "");
}

#[test]
fn merging_targets_appends_new_entries_and_replaces_an_update_in_place() {
    let first = target("first.example:9000", "first-destination");
    let second = target("second.example:9000", "second-destination");
    let new = target("third.example:9000", "third-destination");
    let existing = [first.clone(), second.clone()];

    assert_eq!(BucketTargetSys::merged_targets(&existing, &new, false).unwrap(), [first.clone(), second.clone(), new.clone()]);
    assert_eq!(BucketTargetSys::merged_targets(&existing, &new, true).unwrap(), existing);
    let updated = admin_types::BucketTarget { bandwidth_limit: 512, secure: true, ..second };
    let merged = BucketTargetSys::merged_targets(&existing, &updated, true).unwrap();
    assert_eq!(merged, [first, updated]);
    assert_eq!(existing[1].bandwidth_limit, 0);
}

#[test]
fn merging_targets_reports_the_existing_bucket_for_an_arn_or_endpoint_conflict() {
    let existing = target("same.example:9000", "current-destination");
    let endpoint_conflict = target("same.example:9000", "other-destination");
    for (request, update) in [(&existing, false), (&endpoint_conflict, false), (&endpoint_conflict, true)] {
        let error = BucketTargetSys::merged_targets(std::slice::from_ref(&existing), request, update).unwrap_err();
        let conflict = error.downcast_ref::<BucketRemoteAlreadyExists>().expect("typed target conflict");
        assert_eq!(conflict.bucket, "current-destination");
    }
}

pub(super) fn target_registry_without_probes() -> BucketTargetSys {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let http = reqwest::Client::builder()
        .no_proxy()
        .tls_certs_only(std::iter::empty::<reqwest::Certificate>())
        .build()
        .unwrap();
    BucketTargetSys {
        rw_mutex: Default::default(),
        arn_remotes_map: Default::default(),
        targets_map: Default::default(),
        h_mutex: Default::default(),
        hc: Default::default(),
        hc_client: super::health_client::HealthClient { http: Arc::new(http) },
        a_mutex: Default::default(),
        arn_errs_map: Default::default(),
        repl: &app.repl,
        buckets: &app.buckets,
        app,
        me: std::sync::Weak::new(),
    }
}

#[test]
fn target_lookup_reuses_a_matching_arn_or_uses_the_supplied_deployment_id() {
    let registry = target_registry_without_probes();
    let mut recorded = target("peer.example:9000", "catalog");
    recorded.source_bucket = "catalog".into();
    recorded.secure = true;
    recorded.region = "us-east-1".into();
    recorded.credentials.access_key = "fixture-access-one".into();
    registry.targets_map.lock().insert("catalog".into(), vec![recorded.clone()]);

    assert_eq!(registry.get_remote_arn("catalog", None, "fixed-id"), (String::new(), false));
    assert_eq!(registry.get_remote_arn("catalog", Some(&recorded), "fixed-id"), (recorded.arn.clone(), true));
    let mut different_account = recorded.clone();
    different_account.credentials.access_key = "fixture-access-two".into();
    assert_eq!(
        registry.get_remote_arn("catalog", Some(&different_account), "fixed-id"),
        ("arn:s3lite:replication:us-east-1:fixed-id:catalog".into(), false),
    );
    different_account.type_ = Default::default();
    assert_eq!(registry.get_remote_arn("catalog", Some(&different_account), "fixed-id"), (String::new(), false));

    let ctx = Ctx::background();
    assert_eq!(registry.get_remote_bucket_target_by_arn(&ctx, "catalog", &recorded.arn), recorded);
    assert_eq!(registry.get_remote_bucket_target_by_arn(&ctx, "unknown", &recorded.arn), admin_types::BucketTarget::default());
    let peer = |endpoint: &str| admin_types::PeerInfo { endpoint: endpoint.into(), ..Default::default() };
    assert_eq!(registry.get_remote_arn_for_peer("catalog", &peer("https://peer.example:9000")), recorded.arn);
    assert_eq!(registry.get_remote_arn_for_peer("catalog", &peer("http://peer.example:9000")), "");
    assert_eq!(registry.get_remote_arn_for_peer("catalog", &peer("not an endpoint")), "");
}

#[test]
fn target_registry_tracks_refresh_failures_and_marks_known_endpoints_offline() {
    let registry = target_registry_without_probes();
    let endpoint = url::Url::parse("https://peer.example:9000").unwrap();
    assert!(!registry.is_offline(&endpoint));
    registry.mark_offline(&endpoint);
    assert!(registry.health_stats().is_empty());
    registry.init_hc(&endpoint);
    assert!(!registry.is_offline(&endpoint));
    registry.mark_offline(&endpoint);
    assert!(registry.is_offline(&endpoint));
    let health = registry.health_stats();
    assert_eq!(health["peer.example:9000"].scheme, "https");
    assert!(!health["peer.example:9000"].online);

    let arn = "arn:s3lite:replication:us-east-1:fixed-id:catalog";
    registry.mark_refresh_done("catalog", arn);
    registry.inc_target_err("catalog", arn);
    assert!(!registry.is_reloading_target("catalog", arn));
    assert!(registry.arn_errs_map.lock().is_empty());
    registry.mark_refresh_in_progress("catalog", arn);
    registry.inc_target_err("catalog", arn);
    registry.mark_refresh_in_progress("catalog", arn);
    assert!(registry.is_reloading_target("catalog", arn));
    assert_eq!(registry.arn_errs_map.lock()[arn].count, 2);
    registry.mark_refresh_done("catalog", arn);
    assert!(!registry.is_reloading_target("catalog", arn));
    assert_eq!(registry.arn_errs_map.lock()[arn].count, 2);
}

#[test]
fn target_listing_filters_by_bucket_and_type_and_overlays_current_endpoint_health() {
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut replicated = target("peer.example:9000", "catalog-copy");
    replicated.online = true;
    let mut unclassified = target("backup.example:9000", "backup-copy");
    unclassified.type_ = Default::default();
    unclassified.online = true;
    let unrelated = target("reports.example:9000", "reports-copy");
    registry.targets_map.lock().extend([
        ("catalog".into(), vec![replicated.clone(), unclassified.clone()]),
        ("reports".into(), vec![unrelated.clone()]),
    ]);
    let last_online = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let downtime = Duration::from_secs(21);
    let (current, average, peak) = (Duration::from_millis(3), Duration::from_millis(4), Duration::from_millis(7));
    registry.hc.lock().insert(replicated.endpoint.clone(), EpHealth {
        online: false,
        last_online,
        offline_duration: downtime,
        latency: LatencyStat { curr: current, avg: average, peak, ..Default::default() },
        ..Default::default()
    });

    let listed = registry.list_targets(&ctx, "catalog", "replication");
    let [listed] = listed.as_slice() else { panic!("expected one replication target") };
    assert_eq!(listed.arn, replicated.arn);
    assert!(!listed.online);
    assert_eq!((listed.last_online, listed.total_downtime), (last_online, downtime));
    assert_eq!((listed.latency.curr, listed.latency.avg, listed.latency.max), (current, average, peak));

    let listed = registry.list_targets(&ctx, "catalog", "");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[1], unclassified);
    assert_eq!(registry.list_bucket_targets(&ctx, "catalog").unwrap().targets, [replicated.clone(), unclassified]);

    let mut all: Vec<_> = registry.list_targets(&ctx, "", "replication").into_iter().map(|item| item.arn).collect();
    all.sort();
    assert_eq!(all, [replicated.arn, unrelated.arn]);
    assert!(registry.list_targets(&ctx, "catalog", "other").is_empty());
    assert!(registry.list_targets(&ctx, "missing", "").is_empty());
    let error = registry.list_bucket_targets(&ctx, "missing").unwrap_err();
    assert_eq!(error.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, "missing");
}

#[test]
fn rebuilding_health_deduplicates_shared_endpoints_and_keeps_recent_observations() {
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut first = target("shared.example:9000", "first-copy");
    first.secure = true;
    let mut second = target("shared.example:9000", "second-copy");
    second.secure = true;
    let fresh = target("fresh.example:9000", "new-copy");
    registry.targets_map.lock().extend([
        ("first".into(), vec![first.clone(), fresh.clone()]),
        ("second".into(), vec![second]),
    ]);
    let last_online = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let last_hc_at = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let offline_duration = Duration::from_secs(5);
    let latency_peak = Duration::from_millis(11);
    registry.hc.lock().extend([
        (first.endpoint.clone(), EpHealth {
            endpoint: first.endpoint.clone(),
            last_online,
            last_hc_at,
            offline_duration,
            latency: LatencyStat { peak: latency_peak, ..Default::default() },
            ..Default::default()
        }),
        ("retired.example:9000".into(), EpHealth::default()),
    ]);

    registry.reload_health_checkers(&ctx);

    let health = registry.health_stats();
    assert_eq!(health.len(), 2);
    assert!(!health.contains_key("retired.example:9000"));
    let shared = &health[&first.endpoint];
    assert_eq!((shared.endpoint.as_str(), shared.scheme.as_str()), (first.endpoint.as_str(), "https"));
    assert_eq!((shared.last_online, shared.last_hc_at), (last_online, last_hc_at));
    assert_eq!((shared.offline_duration, shared.latency.peak), (offline_duration, latency_peak));
    let fresh_health = &health[&fresh.endpoint];
    assert_eq!(fresh_health.scheme, "http");
    assert!(fresh_health.online);
    assert_eq!(fresh_health.offline_duration, Duration::ZERO);
}

#[test]
fn deleting_or_clearing_one_bucket_removes_only_its_target_and_arn_entries() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let first = target("first.example:9000", "first-copy");
    let second = target("second.example:9000", "second-copy");
    let retained = target("reports.example:9000", "reports-copy");
    registry.targets_map.lock().extend([
        ("first".into(), vec![first.clone()]),
        ("second".into(), vec![second.clone()]),
        ("reports".into(), vec![retained.clone()]),
    ]);
    for item in [&first, &second, &retained] {
        registry.arn_remotes_map.lock().insert(item.arn.clone(), ArnTarget::default());
    }

    registry.delete("missing");
    assert_eq!(registry.arn_remotes_map.lock().len(), 3);
    registry.delete("first");
    registry.update_all_targets("second", None);

    assert!(registry.list_targets(&ctx, "first", "").is_empty());
    assert!(registry.list_targets(&ctx, "second", "").is_empty());
    assert_eq!(registry.list_targets(&ctx, "", ""), [retained.clone()]);
    let arns = registry.arn_remotes_map.lock();
    assert_eq!(arns.len(), 1);
    assert!(arns.contains_key(&retained.arn));
}

#[tokio::test]
async fn a_new_target_with_an_unrecognized_type_is_refused_before_registration() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut unrecognized = target("peer.example:9000", "catalog-copy");
    unrecognized.type_ = Default::default();

    let error = registry.set_target(&ctx, "catalog", &unrecognized, false).await.unwrap_err();

    assert_eq!(error.downcast_ref::<BucketRemoteArnTypeInvalid>().unwrap().bucket, "catalog");
    assert!(registry.targets_map.lock().is_empty());
    assert!(registry.arn_remotes_map.lock().is_empty());
}

#[tokio::test]
async fn an_invalid_health_endpoint_emits_an_offline_report_and_closes_the_stream() {
    let client = HealthClient::new().unwrap();
    let ctx = Ctx::background();
    let malformed = admin_types::ServerProperties { endpoint: "[bad-ipv6".into(), ..Default::default() };

    let mut reports = client.alive(&ctx.to_token(), vec![malformed]);
    let report = reports.recv().await.expect("the malformed target has a report");

    assert!(!report.online);
    assert!(report.error.unwrap().is::<url::ParseError>());
    assert!(reports.recv().await.is_none());
    assert!(client.alive(&ctx.to_token(), Vec::new()).recv().await.is_none());
}

#[tokio::test]
async fn refreshing_invalid_target_health_does_not_cancel_the_callers_context() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background().child();
    let endpoint = "[bad-ipv6";
    registry.hc.lock().insert(endpoint.into(), EpHealth {
        endpoint: endpoint.into(), online: true, ..Default::default()
    });

    registry.check_endpoints(&ctx).await;

    let health = registry.health_stats();
    assert_eq!(health.len(), 1);
    let report = health.values().next().unwrap();
    assert!(!report.online);
    assert_ne!(report.last_hc_at, s3lite_time::Timestamp::default());
    assert!(!ctx.is_cancelled());
}
