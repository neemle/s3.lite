//! The Object Lock of buckets and writes: what a bucket configures, what a write may carry, what protects a stored version
//! against deletion and overwrite, and who may change a retention.
use anyhow::{Error, Result, anyhow};
use crate::common::{BUCKET, Failure, ctx, lock_with_default_retention, metadata_sys, request_ctx, server_with_bucket};
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys;
use s3lite_bucket_meta::bucket_object_lock_sys::new_bucket_object_lock_sys_over;
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_config::internal::config;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, MakeBucketOptions, ObjectOptions, TransitionOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketConfigUpdates, BucketEncryptionQueries, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
    OBJECT_LOCK_CONFIG, PutObjectLock, buckets, check_bucket_delete_metadata,
    check_object_locked_for_overwrite, check_version_locked_for_overwrite,
    enforce_retention_for_deletion, iam, refuse_locked_marker_overwrite,
};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, PoolDecommissionControl, ReplicationStatsReports, ReplicationStatsUpdates,
};
use s3lite_service_core::cmd::object_lock_requests::{DeleteRetentionCheck, PutLockCheck, PutRetentionRequest};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_ACCESS_DENIED, ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, ERR_NONE,
    ERR_OBJECT_LOCKED,
};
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
use s3lite_testkit::services_server::{TestServer, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

const FUTURE: &str = "2999-01-01T00:00:00Z";
const PAST: &str = "2001-01-01T00:00:00Z";
const VERSION: &str = "7b2fd3d0-8a5c-4a3d-a1de-6f7a2d4c9e11";

async fn locked_server(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("bucket with object lock");
    server
}

fn head(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &target.parse().unwrap(), &map, "10.0.0.1:1", false)
}

fn user_defined(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

type Lookup = dyn Fn() -> Result<ObjectInfo> + Send + Sync;

fn lookup(result: impl Fn() -> Result<ObjectInfo> + Send + Sync + 'static) -> GetObjectInfoFn {
    let result: Arc<Lookup> = Arc::new(result);
    Arc::new(move |_ctx: Ctx, _bucket: String, _object: String, _options: ObjectOptions| -> BoxFuture<'static, Result<ObjectInfo>> {
        let outcome = result();
        Box::pin(async move { outcome })
    })
}

fn stored_with(entries: &[(&str, &str)]) -> GetObjectInfoFn {
    let metadata = user_defined(entries);
    lookup(move || Ok(ObjectInfo { bucket: BUCKET.into(), name: "obj".into(), version_id: VERSION.into(), user_defined: metadata.clone(), ..Default::default() }))
}

fn not_found() -> GetObjectInfoFn {
    lookup(|| Err(Error::new(ObjectNotFound::default())))
}

struct Case<'a> {
    server: &'a TestServer,
    head: ReqHead,
    stored: GetObjectInfoFn,
    retention_perm: APIErrorCode,
    hold_perm: APIErrorCode,
    object: &'a str,
    trusted: bool,
}

impl<'a> Case<'a> {
    fn new(server: &'a TestServer, head: ReqHead) -> Self {
        Case { server, head, stored: not_found(), retention_perm: ERR_NONE, hold_perm: ERR_NONE, object: "obj", trusted: false }
    }

    async fn run(&self) -> std::result::Result<PutObjectLock, APIErrorCode> {
        let ctx = Ctx::background();
        PutLockCheck {
            buckets: &self.server.app.buckets,
            ctx: &ctx,
            request_head: &self.head,
            bucket: BUCKET,
            object: self.object,
            get_object_info_fn: &self.stored,
            retention_perm_err: self.retention_perm,
            legal_hold_perm_err: self.hold_perm,
            replica_trusted: self.trusted,
        }
        .run()
        .await
    }
}

const RETENTION: [(&str, &str); 2] = [("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_object_lock_refuses_a_write_that_asks_for_it() {
    let server = server_with_bucket("olk-nolock").await;
    let lock = Case::new(&server, head("/docs/obj", &[])).run().await.unwrap();
    assert!(!lock.mode.valid() && !lock.legal_hold.status.valid());
    let hold = Case::new(&server, head("/docs/obj", &[("x-amz-object-lock-legal-hold", "ON")])).run().await;
    assert_eq!(hold.err(), Some(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION));
    let retention = Case::new(&server, head("/docs/obj", &RETENTION)).run().await;
    assert_eq!(retention.err(), Some(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION));
    // the configuration of a bucket that cannot be read refuses the write as well
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    *bare.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(bare)));
    *bare.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&bare.buckets.bucket_metadata_sys)));
    let ctx = Ctx::background();
    let request = head("/docs/obj", &[]);
    let outcome = PutLockCheck { buckets: &bare.buckets, ctx: &ctx, request_head: &request, bucket: BUCKET, object: "obj", get_object_info_fn: &not_found(), retention_perm_err: ERR_NONE, legal_hold_perm_err: ERR_NONE, replica_trusted: false }.run().await;
    assert_eq!(outcome.err(), Some(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION));
    assert!(bare.buckets.bucket_object_lock_sys.get_value(BUCKET).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_to_a_locked_bucket_carries_the_retention_and_the_legal_hold_it_asks_for() {
    let server = locked_server("olk-put").await;
    let none = Case::new(&server, head("/docs/obj", &[])).run().await.unwrap();
    assert!(!none.mode.valid());

    let with_retention = Case::new(&server, head("/docs/obj", &RETENTION)).run().await.unwrap();
    assert_eq!(with_retention.mode.0, "GOVERNANCE");
    assert!(with_retention.retain_until.time.is_some());
    let mut denied = Case::new(&server, head("/docs/obj", &RETENTION));
    denied.retention_perm = ERR_ACCESS_DENIED;
    assert_eq!(denied.run().await.err(), Some(ERR_ACCESS_DENIED));

    let hold_headers = [("x-amz-object-lock-legal-hold", "ON")];
    let with_hold = Case::new(&server, head("/docs/obj", &hold_headers)).run().await.unwrap();
    assert_eq!(with_hold.legal_hold.status.0, "ON");
    let mut denied = Case::new(&server, head("/docs/obj", &hold_headers));
    denied.hold_perm = ERR_ACCESS_DENIED;
    assert_eq!(denied.run().await.err(), Some(ERR_ACCESS_DENIED));
    assert!(Case::new(&server, head("/docs/obj", &[("x-amz-object-lock-legal-hold", "MAYBE")])).run().await.is_err());

    let both = [RETENTION[0], RETENTION[1], hold_headers[0]];
    let lock = Case::new(&server, head("/docs/obj", &both)).run().await.unwrap();
    assert!(lock.mode.valid() && lock.legal_hold.status.valid());

    for headers in [vec![("x-amz-object-lock-mode", "GOVERNANCE")], vec![("x-amz-object-lock-mode", "NOPE"), ("x-amz-object-lock-retain-until-date", FUTURE)], vec![("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", PAST)]] {
        assert!(Case::new(&server, head("/docs/obj", &headers)).run().await.is_err(), "{headers:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_default_retention_of_the_bucket_applies_to_a_write_without_its_own() {
    let server = locked_server("olk-default").await;
    metadata_sys(&server).update(&ctx(), BUCKET, OBJECT_LOCK_CONFIG, lock_with_default_retention("COMPLIANCE", 2).into_bytes()).await.unwrap();
    let lock = Case::new(&server, head("/docs/obj", &[])).run().await.unwrap();
    assert_eq!(lock.mode.0, "COMPLIANCE");
    let until = lock.retain_until.time.unwrap();
    assert!(until > Timestamp::now() && until < Timestamp::now() + std::time::Duration::from_secs(3 * 86_400));
    let kept_hold = Case::new(&server, head("/docs/obj", &[("x-amz-object-lock-legal-hold", "OFF")])).run().await.unwrap();
    assert_eq!((kept_hold.mode.0.as_str(), kept_hold.legal_hold.status.0.as_str()), ("COMPLIANCE", "OFF"), "a legal hold header does not suppress the default");
    let mut denied = Case::new(&server, head("/docs/obj", &[]));
    denied.retention_perm = ERR_ACCESS_DENIED;
    assert_eq!(denied.run().await.err(), Some(ERR_ACCESS_DENIED));
    // an own retention beats the default
    let own = Case::new(&server, head("/docs/obj", &RETENTION)).run().await.unwrap();
    assert_eq!(own.mode.0, "GOVERNANCE");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_over_a_locked_version_is_refused_and_over_an_unlocked_one_keeps_what_it_carried() {
    let server = locked_server("olk-overwrite").await;
    let target = format!("/docs/obj?versionId={VERSION}");
    let case = |stored: GetObjectInfoFn| {
        let mut case = Case::new(&server, head(&target, &[]));
        case.stored = stored;
        case
    };
    // protected by retention, by legal hold, or unreadable
    let locked = case(stored_with(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)])).run().await;
    assert_eq!(locked.err(), Some(ERR_OBJECT_LOCKED));
    let held = case(stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).run().await;
    assert_eq!(held.err(), Some(ERR_OBJECT_LOCKED));
    assert!(case(lookup(|| Err(anyhow!("disk gone")))).run().await.is_err());
    // an expired retention and a legal hold that is off are carried to the new write
    let carried = case(stored_with(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", PAST), ("x-amz-object-lock-legal-hold", "OFF")])).run().await.unwrap();
    assert_eq!((carried.mode.0.as_str(), carried.legal_hold.status.0.as_str()), ("GOVERNANCE", "OFF"));
    // a version that is gone or a delete marker has nothing to protect
    assert!(!case(not_found()).run().await.unwrap().mode.valid());
    assert!(!case(lookup(|| Err(Error::new(MethodNotAllowed::default())))).run().await.unwrap().mode.valid());
    // a directory object is looked at as the null version
    let mut directory = Case::new(&server, head("/docs/dir/", &[]));
    directory.object = "dir/";
    directory.stored = stored_with(&[("x-amz-object-lock-legal-hold", "ON")]);
    assert_eq!(directory.run().await.err(), Some(ERR_OBJECT_LOCKED));
    // an invalid version is an invalid request
    assert!(Case::new(&server, head("/docs/obj?versionId=not-a-version", &[])).run().await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trusted_replica_takes_its_lock_from_the_source_and_never_reads_the_destination() {
    let server = locked_server("olk-replica").await;
    let target = format!("/docs/obj?versionId={VERSION}");
    let mut replica = Case::new(&server, head(&target, &[("x-amz-object-lock-legal-hold", "ON")]));
    replica.trusted = true;
    replica.stored = stored_with(&[("x-amz-object-lock-legal-hold", "ON")]);
    let lock = replica.run().await.unwrap();
    assert_eq!(lock.legal_hold.status.0, "ON");
    assert!(!lock.mode.valid(), "the retention of the replica is the one it carries and it carries none");

    let marker = s3lite_services::internal::http::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP;
    let mut removal = Case::new(&server, head("/docs/obj", &[(marker, "2021-01-01T00:00:00Z")]));
    removal.trusted = true;
    let lock = removal.run().await.unwrap();
    assert!(!lock.mode.valid(), "a retention removal of a replica");
    let mut with_values = Case::new(&server, head("/docs/obj", &[(marker, "2021-01-01T00:00:00Z"), RETENTION[0], RETENTION[1]]));
    with_values.trusted = true;
    assert_eq!(with_values.run().await.unwrap().mode.0, "GOVERNANCE");
    let mut broken = Case::new(&server, head("/docs/obj", &[RETENTION[0]]));
    broken.trusted = true;
    assert!(!broken.run().await.unwrap().mode.valid(), "a replica tolerates a retention without a date");
    let mut strict = Case::new(&server, head("/docs/obj", &[RETENTION[0]]));
    strict.trusted = false;
    assert!(strict.run().await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retention_a_bucket_configures_is_read_with_its_lock_flag() {
    let server = locked_server("olk-sys").await;
    let sys = server.app.buckets.bucket_object_lock_sys.clone().unwrap();
    let plain = TestServer::start("olk-sys-plain").await;
    plain.make_bucket(BUCKET).await;
    assert!(!plain.app.buckets.bucket_object_lock_sys.get_value(BUCKET).await.unwrap().lock_enabled);
    metadata_sys(&server).update(&ctx(), BUCKET, OBJECT_LOCK_CONFIG, lock_with_default_retention("GOVERNANCE", 3).into_bytes()).await.unwrap();
    let retention = sys.get_value(BUCKET).await.unwrap();
    assert!(retention.lock_enabled);
    assert_eq!(retention.mode.0, "GOVERNANCE");
    assert_eq!(retention.validity, chrono::Duration::days(3));
    let (versioning, config) = check_bucket_delete_metadata(&server.app.buckets, BUCKET).await.unwrap();
    assert!(versioning.is_some() && config.lock_enabled);
}

fn retention_info(mode: &str, until: &str) -> ObjectInfo {
    ObjectInfo { user_defined: user_defined(&[("x-amz-object-lock-mode", mode), ("x-amz-object-lock-retain-until-date", until)]), ..Default::default() }
}

#[test]
fn a_version_is_protected_from_expiry_by_a_legal_hold_or_an_active_retention() {
    let ctx = Ctx::background();
    assert!(!enforce_retention_for_deletion(&ctx, &ObjectInfo { delete_marker: true, user_defined: user_defined(&[("x-amz-object-lock-legal-hold", "ON")]), ..Default::default() }));
    assert!(enforce_retention_for_deletion(&ctx, &ObjectInfo { user_defined: user_defined(&[("x-amz-object-lock-legal-hold", "ON")]), ..Default::default() }));
    assert!(!enforce_retention_for_deletion(&ctx, &ObjectInfo { user_defined: user_defined(&[("x-amz-object-lock-legal-hold", "OFF")]), ..Default::default() }));
    assert!(enforce_retention_for_deletion(&ctx, &retention_info("GOVERNANCE", FUTURE)));
    assert!(enforce_retention_for_deletion(&ctx, &retention_info("COMPLIANCE", FUTURE)));
    assert!(!enforce_retention_for_deletion(&ctx, &retention_info("COMPLIANCE", PAST)));
    assert!(!enforce_retention_for_deletion(&ctx, &ObjectInfo::default()));
}

fn object_to_delete() -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: "obj".into(), version_id: VERSION.into() }, ..Default::default() }
}

fn root() -> auth::Credentials {
    auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_locked_version_is_refused_unless_the_retention_ran_out_or_governance_is_bypassed() {
    let server = locked_server("olk-delete").await;
    let auth = AuthCtx::of(server.app);
    let allowed = server.add_user("bypasser", "bypassersecret1234", Some(&serde_json::json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:BypassGovernanceRetention"], "Resource": ["arn:aws:s3:::docs/*"]}]}).to_string())).await;
    let nobody = server.add_user("nobody", "nobodysecret123456", None).await;
    let victim = object_to_delete();
    let plain_ctx = request_ctx(&root(), true, BUCKET, "obj");
    let plain = head("/docs/obj", &[]);
    let bypass = head("/docs/obj", &[("x-amz-bypass-governance-retention", "true")]);

    // the read of the stored version failed
    let marker = ObjectInfo { delete_marker: true, ..Default::default() };
    let purge = ObjectInfo { version_purge_status: s3lite_services::internal::bucket::replication::VersionPurgeStatusType("PENDING".into()), ..Default::default() };
    let guard = DeleteRetentionCheck { auth: &auth, ctx: &plain_ctx, request_head: &plain, bucket: BUCKET, object: &victim };
    guard.enforce_bypass(&marker, Some(Error::new(MethodNotAllowed::default()))).await.unwrap();
    guard.enforce_bypass(&purge, Some(Error::new(MethodNotAllowed::default()))).await.unwrap();
    guard.enforce_bypass(&ObjectInfo::default(), Some(Error::new(ObjectNotFound::default()))).await.unwrap();
    guard.enforce_bypass(&ObjectInfo::default(), Some(Error::new(VersionNotFound::default()))).await.unwrap();
    assert!(guard.enforce_bypass(&ObjectInfo::default(), Some(Error::new(MethodNotAllowed::default()))).await.is_err(), "a method that is not allowed on a version that is no marker");
    assert!(guard.enforce_bypass(&ObjectInfo::default(), Some(anyhow!("disk gone"))).await.is_err());

    // a legal hold, active compliance and governance without a bypass
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&guard.enforce_bypass(&ObjectInfo { user_defined: user_defined(&[("x-amz-object-lock-legal-hold", "ON")]), ..Default::default() }, None).await.failure()).is_some());
    assert!(guard.enforce_bypass(&retention_info("COMPLIANCE", FUTURE), None).await.is_err());
    guard.enforce_bypass(&retention_info("COMPLIANCE", PAST), None).await.unwrap();
    assert!(guard.enforce_bypass(&retention_info("GOVERNANCE", FUTURE), None).await.is_err());
    guard.enforce_bypass(&retention_info("GOVERNANCE", PAST), None).await.unwrap();
    guard.enforce_bypass(&ObjectInfo::default(), None).await.unwrap();

    // governance with the bypass header: the owner and the holder of the permission may, others may not
    let owner = DeleteRetentionCheck { auth: &auth, ctx: &plain_ctx, request_head: &bypass, bucket: BUCKET, object: &victim };
    owner.enforce_bypass(&retention_info("GOVERNANCE", FUTURE), None).await.unwrap();
    let permitted_ctx = request_ctx(&allowed, false, BUCKET, "obj");
    let permitted = DeleteRetentionCheck { auth: &auth, ctx: &permitted_ctx, request_head: &bypass, bucket: BUCKET, object: &victim };
    permitted.enforce_bypass(&retention_info("GOVERNANCE", FUTURE), None).await.unwrap();
    let refused_ctx = request_ctx(&nobody, false, BUCKET, "obj");
    let refused = DeleteRetentionCheck { auth: &auth, ctx: &refused_ctx, request_head: &bypass, bucket: BUCKET, object: &victim };
    let error = refused.enforce_bypass(&retention_info("GOVERNANCE", FUTURE), None).await.failure();
    assert!(s3lite_errkit::has(&error, &AuthTokenError::Authentication));
    // a context without request info cannot be told apart from a caller without the permission
    let bare_ctx = Ctx::background();
    let anonymous = DeleteRetentionCheck { auth: &auth, ctx: &bare_ctx, request_head: &bypass, bucket: BUCKET, object: &victim };
    assert!(anonymous.enforce_bypass(&retention_info("GOVERNANCE", FUTURE), None).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retention_may_be_extended_but_shortened_only_for_governance_by_one_who_may_bypass_it() {
    let server = locked_server("olk-retention").await;
    let user = server.add_user("retainer", "retainersecret1234", Some(&serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:PutObjectRetention"], "Resource": ["arn:aws:s3:::docs/*"], "Condition": {"NumericLessThanEquals": {"s3:object-lock-remaining-retention-days": "30"}}},
        {"Effect": "Allow", "Action": ["s3:BypassGovernanceRetention"], "Resource": ["arn:aws:s3:::docs/allowed/*"]}]}).to_string())).await;
    let requested = |mode: &str, until: Option<&str>| objectlock::ObjectRetention {
        mode: objectlock::RetMode(mode.to_string()),
        retain_until_date: objectlock::RetentionDate { time: until.map(|text| Timestamp::parse_rfc3339(text).unwrap()) },
        ..Default::default()
    };
    let soon = (Timestamp::now() + std::time::Duration::from_secs(10 * 86_400 + 3_600)).to_rfc3339_secs();
    let far = (Timestamp::now() + std::time::Duration::from_secs(100 * 86_400)).to_rfc3339_secs();
    let request_head = head("/docs/obj", &[]);
    let bypass_head = head("/docs/allowed/obj", &[("x-amz-bypass-governance-retention", "true")]);
    let plain_bypass_head = head("/docs/obj", &[("x-amz-bypass-governance-retention", "true")]);
    let allowed = |retention: &objectlock::ObjectRetention, head: &ReqHead, cred: &auth::Credentials| {
        let (retention, head, cred) = (retention.clone(), head.clone(), cred.clone());
        let iam = &server.app.iam;
        async move { PutRetentionRequest { iam, request_head: &head, retention: &retention, cred: &cred, owner: false }.is_action_allowed(policy::PUT_OBJECT_RETENTION_ACTION, BUCKET, "obj").await }
    };

    // the conditions of the policy see the days that remain, rounded up; an anonymous caller is never allowed
    assert!(allowed(&requested("GOVERNANCE", Some(&soon)), &request_head, &user).await);
    assert!(!allowed(&requested("GOVERNANCE", Some(&far)), &request_head, &user).await);
    assert!(allowed(&requested("", None), &request_head, &user).await, "clearing the retention has no days left");
    assert!(allowed(&requested("GOVERNANCE", Some(PAST)), &request_head, &user).await, "a date in the past has none either");
    assert!(!allowed(&requested("GOVERNANCE", Some(&soon)), &request_head, &auth::Credentials::default()).await);
    let exact = (Timestamp::now() + std::time::Duration::from_secs(86_400 * 30)).to_rfc3339_secs();
    assert!(allowed(&requested("GOVERNANCE", Some(&exact)), &request_head, &user).await, "just under 30 days still rounds to 30");

    let enforce = |stored: ObjectInfo, retention: objectlock::ObjectRetention, head: ReqHead| {
        let iam = &server.app.iam;
        let user = user.clone();
        async move { PutRetentionRequest { iam, request_head: &head, retention: &retention, cred: &user, owner: false }.enforce_bypass(&Ctx::background(), &stored).await }
    };
    let stored = |mode: &str, until: &str| ObjectInfo { bucket: BUCKET.into(), name: "obj".into(), ..retention_info(mode, until) };
    enforce(ObjectInfo::default(), requested("GOVERNANCE", Some(FUTURE)), request_head.clone()).await.unwrap();
    enforce(stored("GOVERNANCE", PAST), requested("", None), request_head.clone()).await.unwrap();
    enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2999-06-01T00:00:00Z")), request_head.clone()).await.unwrap();
    enforce(stored("COMPLIANCE", FUTURE), requested("COMPLIANCE", Some("2999-06-01T00:00:00Z")), request_head.clone()).await.unwrap();
    let locked = |error: Error| s3lite_errkit::find::<_, ObjectLocked>(&error).is_some();
    assert!(locked(enforce(stored("COMPLIANCE", FUTURE), requested("COMPLIANCE", Some("2998-01-01T00:00:00Z")), request_head.clone()).await.failure()));
    assert!(locked(enforce(stored("COMPLIANCE", FUTURE), requested("GOVERNANCE", Some(FUTURE)), request_head.clone()).await.failure()));
    assert!(locked(enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2998-01-01T00:00:00Z")), request_head.clone()).await.failure()), "no bypass header");
    let denied = enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2998-01-01T00:00:00Z")), plain_bypass_head).await.failure();
    assert!(s3lite_errkit::has(&denied, &AuthTokenError::Authentication), "the header alone is not enough");
    let mut allowed_object = stored("GOVERNANCE", FUTURE);
    allowed_object.name = "allowed/obj".into();
    let shortened = requested("GOVERNANCE", Some("2998-01-01T00:00:00Z"));
    let permitted = PutRetentionRequest { iam: &server.app.iam, request_head: &bypass_head, retention: &shortened, cred: &user, owner: false };
    permitted.enforce_bypass(&Ctx::background(), &allowed_object).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overwrite_is_refused_while_a_lock_protects_the_stored_version() {
    let server = locked_server("olk-overwrite-check").await;
    let sys = server.objects().sys_dirs().clone();
    let ctx = Ctx::background();
    let buckets = &server.app.buckets;

    // the system volume has no object lock, nor has a bucket that does not lock
    check_object_locked_for_overwrite(&*buckets.bucket_object_lock_sys, &ctx, (&sys, sys.meta(), "any"), &stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();
    let plain = TestServer::start("olk-overwrite-plain").await;
    plain.make_bucket(BUCKET).await;
    check_object_locked_for_overwrite(&*plain.app.buckets.bucket_object_lock_sys, &ctx, (&sys, BUCKET, "obj"), &stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();

    let overwrite = |stored: GetObjectInfoFn| {
        let (sys, ctx) = (sys.clone(), ctx.clone());
        let buckets = &server.app.buckets;
        async move { check_object_locked_for_overwrite(&*buckets.bucket_object_lock_sys, &ctx, (&sys, BUCKET, "obj"), &stored).await }
    };
    overwrite(not_found()).await.unwrap();
    overwrite(stored_with(&[])).await.unwrap();
    assert!(overwrite(stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.is_err());
    assert!(overwrite(stored_with(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)])).await.is_err());
    overwrite(stored_with(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", PAST)])).await.unwrap();
    assert!(overwrite(lookup(|| Err(anyhow!("disk gone")))).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_is_refused_for_overwrite_whatever_the_configuration_of_the_bucket_when_it_is_protected() {
    let server = locked_server("olk-version-check").await;
    let sys = server.objects().sys_dirs().clone();
    let ctx = Ctx::background();
    let check = |bucket: &'static str, version: &'static str, stored: GetObjectInfoFn| {
        let (sys, ctx) = (sys.clone(), ctx.clone());
        async move { check_version_locked_for_overwrite(&ctx, &sys, (bucket, "obj", version), &stored, TransitionOptions::default()).await }
    };
    let meta = Box::leak(sys.meta().to_string().into_boxed_str());
    check(meta, VERSION, stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();
    check(BUCKET, VERSION, not_found()).await.unwrap();
    check(BUCKET, "", stored_with(&[])).await.unwrap();
    let error = check(BUCKET, VERSION, stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.failure();
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some());
    assert!(check(BUCKET, "", stored_with(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)])).await.is_err());
    assert!(check(BUCKET, VERSION, lookup(|| Err(anyhow!("disk gone")))).await.is_err());
}

#[test]
fn a_delete_marker_may_not_replace_a_protected_version() {
    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "obj");
    let protected = retention_info("GOVERNANCE", FUTURE);
    let free = ObjectInfo::default();
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &free, None).unwrap();
    assert!(refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, None).is_err());
    let gone = s3lite_errkit::Shared::new(Error::new(ObjectNotFound::default()));
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, Some(&gone)).unwrap();
    let marker = s3lite_errkit::Shared::new(Error::new(MethodNotAllowed::default()));
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, Some(&marker)).unwrap();
    let broken = s3lite_errkit::Shared::new(anyhow!("disk gone"));
    assert!(refuse_locked_marker_overwrite(&ctx, object, VERSION, &free, Some(&broken)).failure().to_string().contains("disk gone"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_directory_object_with_a_version_of_its_own_is_looked_at_as_that_version_and_bad_headers_are_refused() {
    let server = locked_server("olk-dir-version").await;
    let mut directory = Case::new(&server, head(&format!("/docs/dir/?versionId={VERSION}"), &[]));
    directory.object = "dir/";
    directory.stored = stored_with(&[("x-amz-object-lock-legal-hold", "ON")]);
    assert_eq!(directory.run().await.err(), Some(ERR_OBJECT_LOCKED));

    let bad_hold = Case::new(&server, head("/docs/obj", &[("x-amz-object-lock-legal-hold", "MAYBE")]));
    assert!(bad_hold.run().await.is_err(), "a legal hold that is neither ON nor OFF");
    let mut bad_date = Case::new(&server, head("/docs/obj", &[RETENTION[0], ("x-amz-object-lock-retain-until-date", "tomorrow")]));
    bad_date.trusted = true;
    assert!(bad_date.run().await.is_err(), "a replica tolerates only retention headers that are missing, not wrong");
}
