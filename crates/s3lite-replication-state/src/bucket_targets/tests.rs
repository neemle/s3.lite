//! The liveness of the endpoints of the remote targets, the matching of a peer site to its target and the reading of the stored
//! target configuration.
use super::*;
use crate::bucket_targets::part_01_default_health_check_duration::{BucketTargetSys, DEFAULT_HEALTH_CHECK_DURATION};
use crate::bucket_targets::part_03_impl_bucket_target_sys::{generate_arn, new_bucket_target_sys};
use crate::replication_state_slots::ReplicationStateSlots;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::parse_bucket_target_config;
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetCatalog, RemoteTargetHealth, SitePeerTargetArns,
};
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::endpoint::url;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::admin_types;
use crate::cmd::AppState;
use s3lite_ctx::Ctx;
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::sync::atomic::{AtomicU16, Ordering};

fn target(endpoint: &str, bucket: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget {
        source_bucket: "src".to_string(),
        endpoint: endpoint.to_string(),
        target_bucket: bucket.to_string(),
        type_: admin_types::REPLICATION_SERVICE,
        arn: format!("arn:minio:replication::{endpoint}:{bucket}"),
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
