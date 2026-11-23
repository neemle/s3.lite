//! The edges of the speed tests: the capacity they need, who may run the object test and in which bucket, the bucket that the
//! test makes and removes, and the locks of the network tests.
use super::admin_support::admin_call;
use super::faulty_objects::FaultyObjects;
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::admin_handlers::{is_allowed_rw_access, make_object_perf_bucket, validate_obj_perf_options};
use crate::cmd::admin_router::AdminAPIHandlers;
use crate::cmd::peer_rest_server::reply;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::cmd::versioning;
use s3lite_metacache::cmd::metacache_set::lock;
use s3lite_metacache::host::MetacacheHost;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AuthPorts, BucketConfigRules, BucketVersioningQueries, ClusterStorageInfo,
    GLOBAL_OBJECT_PERF_BUCKET, IamStoreSlots, PoolDecommissionControl, PoolInventory, SrDepsPorts,
    get_total_usable_capacity_free, handlers, site_replication_system,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::auth;
use std::time::Duration;

const SMALL: &str = "size=4096&concurrent=1&duration=1s&autotune=false";

fn json_lines(text: &str) -> Vec<serde_json::Value> {
    text.lines().filter(|line| !line.trim().is_empty()).map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{line}: {error}"))).collect()
}

async fn capacity_of(server: &TestServer) -> (admin_types::StorageInfo, u64) {
    let info = server.objects().storage_info(&s3lite_ctx::Ctx::background(), false).await;
    let free = get_total_usable_capacity_free(&info.disks, &info);
    (info, free)
}

async fn allow_speed_tests(server: &TestServer, actions: &str) {
    assert_eq!(server.put("/api/v1/users/tester", r#"{"secretKey":"tester-secret-12","status":"enabled"}"#).await.status, 200);
    let policy = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["admin:OBDInfo"]}},{{"Effect":"Allow","Action":[{actions}],"Resource":["arn:aws:s3:::*"]}}]}}"#);
    let made = server.put("/api/v1/policies/speed", policy).await;
    assert_eq!(made.status, 200, "{}", made.text());
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=speed&userOrGroup=tester&isGroup=false", "").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_capacity_of_a_speed_test_is_checked_before_it_runs_and_the_autotune_is_kept_only_when_it_fits() {
    let server = TestServer::start("speed-capacity").await;
    let (info, free) = capacity_of(&server).await;
    let ctx = s3lite_ctx::Ctx::background();
    let (enough, _, _) = validate_obj_perf_options(&ctx, &info, 1, 1024, false);
    assert!(enough);
    let (enough, tune, message) = validate_obj_perf_options(&ctx, &info, 1, free as i64 + 1, true);
    assert_eq!((enough, tune), (false, false));
    assert!(message.starts_with("not enough usable space available to perform speedtest"), "{message}");
    let tight = (free / 4 * 3) as i64;
    assert_eq!(validate_obj_perf_options(&ctx, &info, 1, tight, true), (true, false, String::new()), "one more request would not fit: no autotune");
    assert_eq!(validate_obj_perf_options(&ctx, &info, 1, 1024, true), (true, true, String::new()));
    assert_eq!(validate_obj_perf_options(&ctx, &info, 1, 1024, false), (true, false, String::new()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_who_may_read_and_write_the_bucket_runs_the_object_test_once_root_access_is_off() {
    let server = TestServer::start_listening("speed-readwrite").await;
    allow_speed_tests(&server, r#""s3:GetObject","s3:PutObject""#).await;
    assert_eq!(server.put("/api/v1/config/kv", "api root_access=off").await.status, 200);
    let ran = server.send(server.call("POST", &format!("/api/v1/speedtest/object?{SMALL}")).as_user("tester", "tester-secret-12")).await;
    assert_eq!(ran.status, 200, "{}", ran.text());
    assert!(!json_lines(&ran.text()).is_empty(), "{}", ran.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_who_may_read_but_not_write_is_refused_the_object_test() {
    let server = TestServer::start("speed-readonly").await;
    allow_speed_tests(&server, r#""s3:GetObject""#).await;
    assert_eq!(server.put("/api/v1/config/kv", "api root_access=off").await.status, 200);
    let refused = server.send(server.call("POST", &format!("/api/v1/speedtest/object?{SMALL}")).as_user("tester", "tester-secret-12")).await;
    assert_eq!(refused.status, 403, "{}", refused.text());
    let (call, _) = admin_call(&server, "POST", "/", &[]);
    let (read, write) = is_allowed_rw_access(server.app, &call, &auth::Credentials { access_key: "tester".to_string(), ..Default::default() }, GLOBAL_OBJECT_PERF_BUCKET).await;
    assert_eq!((read, write), (true, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_test_in_a_bucket_of_its_own_keeps_the_bucket_and_one_that_is_kept_leaves_its_data() {
    let server = TestServer::start_listening("speed-buckets").await;
    server.make_bucket("mine").await;
    let own = server.post(&format!("/api/v1/speedtest/object?{SMALL}&bucket=mine"), "").await;
    assert_eq!(own.status, 200, "{}", own.text());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(server.objects().get_bucket_info(&s3lite_ctx::Ctx::background(), "mine", Default::default()).await.is_ok(), "the bucket of the caller stays");
    let kept = server.post(&format!("/api/v1/speedtest/object?{SMALL}&noclear=true"), "").await;
    assert_eq!(kept.status, 200, "{}", kept.text());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let again = server.post(&format!("/api/v1/speedtest/object?{SMALL}&noclear=true"), "").await;
    assert_eq!(again.status, 200, "a bucket that is there already is used: {}", again.text());
    let tuned = server.post("/api/v1/speedtest/object?size=4096&concurrent=1&duration=1s&autotune=true", "").await;
    assert_eq!(tuned.status, 200, "{}", tuned.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_for_the_test_that_cannot_be_made_refuses_the_test() {
    let server = TestServer::start("speed-no-bucket").await;
    FaultyObjects::install(server.app).fail("make_bucket");
    let refused = server.post(&format!("/api/v1/speedtest/object?{SMALL}"), "").await;
    assert_eq!(refused.status, 500, "{}", refused.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_of_the_test_is_versioned_for_site_replication_and_may_be_there_already() {
    let server = TestServer::start("speed-bucket-sites").await;
    let objects = server.objects();
    let ctx = s3lite_ctx::Ctx::background();
    assert!(!make_object_perf_bucket(server.app, &ctx, objects.as_ref(), "perf-one").await.expect("a new bucket"));
    assert!(make_object_perf_bucket(server.app, &ctx, objects.as_ref(), "perf-one").await.expect("a bucket that is there"));
    *site_replication_system(&server.app.repl).enabled.write() = true;
    assert!(!make_object_perf_bucket(server.app, &ctx, objects.as_ref(), "perf-two").await.expect("a versioned bucket"));
    *site_replication_system(&server.app.repl).enabled.write() = false;
    let versioning = server.app.buckets.bucket_metadata_sys.get_versioning_config("perf-two").await.expect("the versioning of the bucket");
    assert!(versioning.0.expect("a versioning config").enabled(), "the bucket of a site replication is versioned");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_tests_wait_for_their_lock_and_give_up_with_the_client() {
    let server = TestServer::start("speed-locks").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let objects = server.objects();
    let meta = objects.sys_dirs().meta().to_string();
    let handlers = AdminAPIHandlers::of(server.app);
    let (call, _) = admin_call(&server, "POST", "/api/v1/speedtest/site?duration=1s", &[]);
    let not_enabled = handlers.site_net_perf(&call, &objects).await.err().expect("no site replication");
    assert_eq!(not_enabled.0.status(), 501);
    for (name, path) in [("netperf", "/api/v1/speedtest/net?duration=1s"), ("site-net-perf", "/api/v1/speedtest/site?duration=1s")] {
        *site_replication_system(&server.app.repl).enabled.write() = name == "site-net-perf";
        let lock = objects.new_ns_lock(&meta, &[name]);
        let held = lock.get_lock(&s3lite_ctx::Ctx::background(), &server.app.infra.operation_timeout).await.expect("the lock is free");
        let (call, ctx) = admin_call(&server, "POST", path, &[]);
        let canceling = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            ctx.cancel();
        });
        let reply = if name == "netperf" { handlers.netperf_handler(call).await } else { handlers.site_net_perf(&call, &objects).await };
        canceling.await.unwrap();
        let refused = reply.err().expect("the lock is taken");
        assert!(refused.0.status().as_u16() >= 400, "{name}");
        lock.unlock_exclusive(held);
    }
    let (call, _) = admin_call(&server, "POST", "/api/v1/speedtest/site?duration=1s", &[]);
    let site = handlers.site_net_perf(&call, &objects).await.ok().expect("a site replication without sites tests none");
    assert_eq!(site.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_tests_need_the_health_info_action() {
    let server = TestServer::start("speed-denied").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    for path in ["/api/v1/speedtest/object", "/api/v1/speedtest/drive", "/api/v1/speedtest/net", "/api/v1/speedtest/site"] {
        let denied = server.send(server.call("POST", path).as_user("nobody", "nobody-secret-12")).await;
        assert_eq!(denied.status, 403, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_of_the_test_whose_versioning_cannot_be_set_is_an_error() {
    let server = TestServer::start("speed-versioning").await;
    FaultyObjects::install(server.app).pretend_buckets_are_made();
    *site_replication_system(&server.app.repl).enabled.write() = true;
    let objects = server.objects();
    let made = make_object_perf_bucket(server.app, &s3lite_ctx::Ctx::background(), objects.as_ref(), "perf-three").await;
    *site_replication_system(&server.app.repl).enabled.write() = false;
    assert!(made.is_err(), "the bucket that was not made has no versioning to set");
}
