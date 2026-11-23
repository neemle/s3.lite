use anyhow::Result;
use s3lite_bucket_meta::BucketMetadataSys;
use s3lite_bucket_meta::ports_impl::concrete_bucket_metadata_sys;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::engine_vocab::ObjectLockState;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{
    AuthCtx, BucketConfigUpdates, OBJECT_LOCK_CONFIG, ObjectLockStateOps, PoolObjInfo,
    enforce_retention_for_deletion, reduce_pool_lock_state, stored_object_lock_state,
};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_service_core::cmd::object_lock_requests::{DeleteRetentionCheck, PutLockCheck, PutRetentionRequest};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ERR_NONE, ERR_OBJECT_LOCKED};
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Once};

const BUCKET: &str = "docs";
const FUTURE: &str = "2999-01-01T00:00:00Z";
const PAST: &str = "2001-01-01T00:00:00Z";

/// Names a time server whose address cannot be resolved (a port that is no number: no wait for a time-out), before the
/// clock of the process is first read.
fn broken_clock() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| s3lite_kernel::pkg::envname::set_var("S3LITE_NTP_SERVER", "127.0.0.1:no-port"));
}

fn metadata_sys(server: &TestServer) -> Arc<BucketMetadataSys> {
    concrete_bucket_metadata_sys(&server.app.buckets.bucket_metadata_sys)
}

fn lock_with_default_retention(mode: &str, days: u32) -> String {
    format!(r#"<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>{mode}</Mode><Days>{days}</Days></DefaultRetention></Rule></ObjectLockConfiguration>"#)
}

/// A context that carries the request info the authorization reads: who calls and the object it is about.
fn request_ctx(cred: &auth::Credentials, owner: bool, bucket: &str, object: &str) -> Ctx {
    let info = s3lite_services::internal::logger::ReqInfo::default();
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_bucket_name(bucket.to_string());
    info.set_object_name(object.to_string());
    s3lite_services::internal::logger::set_req_info(&Ctx::background(), info)
}

fn info(entries: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { bucket: BUCKET.into(), name: "obj".into(), user_defined: entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect::<HashMap<_, _>>(), ..Default::default() }
}

fn retention(mode: &str, until: &str) -> ObjectInfo {
    info(&[("x-amz-object-lock-mode", mode), ("x-amz-object-lock-retain-until-date", until)])
}

fn head(headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &"/docs/obj".parse().unwrap(), &map, "10.0.0.1:1", false)
}

fn stored(info: ObjectInfo) -> GetObjectInfoFn {
    Arc::new(move |_ctx: Ctx, _bucket: String, _object: String, _options: ObjectOptions| -> BoxFuture<'static, Result<ObjectInfo>> {
        let info = info.clone();
        Box::pin(async move { Ok(info) })
    })
}

async fn locked_server(tag: &str) -> TestServer {
    broken_clock();
    let server = TestServer::start(tag).await;
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.unwrap();
    server
}

#[test]
fn nothing_is_proven_to_have_expired_without_a_clock() {
    broken_clock();
    assert!(objectlock::utc_now_ntp().is_err());
    let ctx = Ctx::background();
    assert!(enforce_retention_for_deletion(&ctx, &retention("COMPLIANCE", PAST)), "an expired retention counts as active");
    assert!(enforce_retention_for_deletion(&ctx, &retention("GOVERNANCE", PAST)));
    assert!(!enforce_retention_for_deletion(&ctx, &ObjectInfo::default()));
}

#[test]
fn copies_of_a_version_are_compared_as_if_every_compliance_retention_were_active() {
    broken_clock();
    let state = |mode: &str, until: &str| ObjectLockState { mode: mode.into(), retain_until: until.into(), ..Default::default() };
    let copy = |lock: &ObjectLockState| {
        let mut user_defined = HashMap::new();
        lock.restore_retention(&mut user_defined);
        PoolObjInfo { index: 0, obj_info: ObjectInfo { user_defined, ..Default::default() }, err: None }
    };
    let copies = [copy(&state("GOVERNANCE", "2999-06-01T00:00:00Z")), copy(&state("COMPLIANCE", PAST))];
    let merged = reduce_pool_lock_state(&copies, &|user_defined| stored_object_lock_state(user_defined));
    assert_eq!(merged.mode, "COMPLIANCE", "an expired compliance copy may still be protected");
}

#[test]
fn a_replicated_update_cannot_remove_a_compliance_lock_whose_expiry_cannot_be_checked() {
    broken_clock();
    let stored = ObjectLockState { mode: "COMPLIANCE".into(), retain_until: PAST.into(), ..Default::default() };
    assert!(stored.compliance_would_weaken(&ObjectLockState::default()));
    let extended = ObjectLockState { mode: "COMPLIANCE".into(), retain_until: FUTURE.into(), ..Default::default() };
    assert!(!stored.compliance_would_weaken(&extended));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_over_a_version_is_refused_when_the_clock_cannot_say_whether_its_retention_ran_out() {
    let server = locked_server("olc-put").await;
    let ctx = Ctx::background();
    let request = head(&[]);
    let versioned = ObjectInfo { version_id: "7b2fd3d0-8a5c-4a3d-a1de-6f7a2d4c9e11".into(), ..retention("GOVERNANCE", PAST) };
    let get = stored(versioned);
    let versioned_head = ReqHead::new(&::http::Method::PUT, &"/docs/obj?versionId=7b2fd3d0-8a5c-4a3d-a1de-6f7a2d4c9e11".parse().unwrap(), &::http::HeaderMap::new(), "10.0.0.1:1", false);
    let outcome = PutLockCheck { buckets: &server.app.buckets, ctx: &ctx, request_head: &versioned_head, bucket: BUCKET, object: "obj", get_object_info_fn: &get, retention_perm_err: ERR_NONE, legal_hold_perm_err: ERR_NONE, replica_trusted: false }.run().await;
    assert_eq!(outcome.err(), Some(ERR_OBJECT_LOCKED));

    // the default retention of the bucket cannot be turned into a date: the configuration stays as it is, as in Go, and the
    // write carries no retention
    metadata_sys(&server).update(&ctx, BUCKET, OBJECT_LOCK_CONFIG, lock_with_default_retention("GOVERNANCE", 1).into_bytes()).await.unwrap();
    let nothing = stored(ObjectInfo::default());
    let outcome = PutLockCheck { buckets: &server.app.buckets, ctx: &ctx, request_head: &request, bucket: BUCKET, object: "obj", get_object_info_fn: &nothing, retention_perm_err: ERR_NONE, legal_hold_perm_err: ERR_NONE, replica_trusted: false }.run().await;
    assert!(!outcome.ok().expect("the write is accepted").mode.valid());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_or_a_retention_change_is_refused_when_the_clock_cannot_be_read() {
    let server = locked_server("olc-delete").await;
    let auth = AuthCtx::of(server.app);
    let root = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    let ctx = request_ctx(&root, true, BUCKET, "obj");
    let plain = head(&[]);
    let victim = ObjectToDelete { object_v: ObjectV { object_name: "obj".into(), version_id: String::new() }, ..Default::default() };
    let guard = DeleteRetentionCheck { auth: &auth, ctx: &ctx, request_head: &plain, bucket: BUCKET, object: &victim };
    assert!(guard.enforce_bypass(&retention("COMPLIANCE", PAST), None).await.is_err());
    assert!(guard.enforce_bypass(&retention("GOVERNANCE", PAST), None).await.is_err());

    let requested = objectlock::ObjectRetention { mode: objectlock::RetMode("GOVERNANCE".into()), retain_until_date: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(FUTURE).unwrap()) }, ..Default::default() };
    let request = PutRetentionRequest { iam: &server.app.iam, request_head: &plain, retention: &requested, cred: &root, owner: true };
    assert!(!request.is_action_allowed(policy::PUT_OBJECT_RETENTION_ACTION, BUCKET, "obj").await, "the conditions of the policy need the date");
    assert!(request.enforce_bypass(&Ctx::background(), &retention("GOVERNANCE", PAST)).await.is_err());
}
