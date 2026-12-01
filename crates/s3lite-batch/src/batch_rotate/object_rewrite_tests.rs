//! The rewrite of one version under its write lock: what a rotation reads, how it re-seals the key, and what it writes
//! back. The object layer is the batch double; the KMS is the builtin key of the server.
#![warn(unused_must_use)]

use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::internal::{auth, kms};
use crate::internal::crypto::Type as _;
use crate::internal::http as xhttp;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, UserIdentity, is_batch_job_authz_error, is_err_object_locked, new_batch_job_submitter_with};

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// The policy of the submitter: it may read a version and write it back.
fn allow_rotation() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document")
}

// A process state that can seal a key: the builtin KMS, and IAM that answers for the submitter.
fn app_with(policies: TestBatchPolicies) -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(policies));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key")));
    app
}

fn rotation() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 { bucket: "photos".to_string(), ..Default::default() }
}

fn submitter_of(app: &'static AppState) -> BatchJobSubmitter {
    new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential")
}

// The metadata of a version sealed the way the server seals one.
async fn sealed_metadata(app: &'static AppState, object: &str, body: &[u8], kind: &'static dyn crypto::Type, key_id: &str, context: kms::Context) -> HashMap<String, String> {
    let mut metadata = HashMap::new();
    let ctx = Ctx::background();
    let content = Box::new(std::io::Cursor::new(body.to_vec()));
    let request = SealRequest { kind: Some(kind), key_id, key: &[], bucket: "photos", object, crypto_ctx: context };
    let (_encrypting, _object_key) = new_encrypt_reader(app.host_ports(), &ctx.to_token(), content, request, &mut metadata).await.expect("the server seals a key for the object");
    metadata
}

struct Fixture {
    store: Arc<BatchObjects>,
    submitter: BatchJobSubmitter,
    app: &'static AppState,
}

// A store holding one SSE-S3 version of `a.jpg`, sealed by this server, and a submitter allowed to rotate it.
async fn fixture(legacy: bool) -> Fixture {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let body = b"rotate me";
    let sealed = sealed_metadata(app, "a.jpg", body, &crypto::S3, "", kms::Context::default()).await;
    let store = Arc::new(BatchObjects::default());
    let stored = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), user_defined: sealed, legacy, ..Default::default() };
    store.versions.lock().unwrap().insert("a.jpg".to_string(), stored);
    store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());
    Fixture { store, submitter: submitter_of(app), app }
}

#[test]
fn the_write_of_a_rotation_targets_the_version_it_read_and_takes_no_lock_of_its_own() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let rotate = rotation();
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: true, version_suspended: false };

    let options = rewrite.options_of("v-1");
    assert_eq!(options.version_id, "v-1", "the rewrite addresses the very version that was read");
    assert!(options.versioned, "a versioned bucket is written as a version");
    assert!(options.no_lock, "the rotation holds the name lock itself; the write must not take another one");
    assert!(!options.version_suspended);
    assert!(rewrite.pools().is_none(), "a deployment without a pools layer has one copy of the version");

    let suspended = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: true };
    let options = suspended.options_of("");
    assert!(options.version_suspended && !options.versioned, "a suspended bucket is written without a new version");
    assert_eq!(options.version_id, "");
}

#[tokio::test]
async fn an_sse_kms_version_that_is_given_no_new_context_keeps_the_one_it_was_sealed_with() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: true, versioned: false, version_suspended: false };

    let context = kms::Context::from([("project".to_string(), "alpha".to_string())]);
    let sealed = sealed_metadata(app, "a.jpg", b"sealed by name", &crypto::S3KMS, "batch-key", context).await;
    let mut plan = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo { name: "a.jpg".to_string(), user_defined: sealed, ..Default::default() }, pool: -1, encryption: NewEncryption { kms_target: true, key_id: "batch-key".to_string(), context: kms::Context::default(), replace_context: false } };
    rewrite.carry_over_kms_context(&mut plan).expect("the stored context reads back");
    assert_eq!(plan.encryption.context.0.get("project").map(String::as_str), Some("alpha"), "a rotation that names no context keeps the one the object has");

    let mut replacing = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo::default(), pool: -1, encryption: NewEncryption { kms_target: true, key_id: String::new(), context: kms::Context::default(), replace_context: true } };
    rewrite.carry_over_kms_context(&mut replacing).expect("a replacement context needs nothing carried over");
    assert!(replacing.encryption.context.0.is_empty(), "a context given by the job replaces the stored one");

    let plain = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };
    let mut sse_s3 = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo::default(), pool: -1, encryption: NewEncryption { kms_target: false, key_id: String::new(), context: kms::Context::default(), replace_context: false } };
    plain.carry_over_kms_context(&mut sse_s3).expect("an SSE-S3 target has no context at all");
    assert!(sse_s3.encryption.context.0.is_empty());
}

#[tokio::test]
async fn a_version_under_a_legal_hold_is_left_exactly_as_it_is() {
    let Fixture { store, submitter, app } = fixture(false).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let mut held = store.versions.lock().unwrap().get("a.jpg").expect("the version is there").clone();
    held.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", held, -1).await.unwrap_err();
    assert!(is_err_object_locked(&error), "a protected version is not rewritten: {error}");
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written for a protected version");
}

#[tokio::test]
async fn a_rotation_the_submitter_may_not_do_is_refused_before_anything_is_read() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let store = Arc::new(BatchObjects::default());
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() }, -1).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "the submitter decides what the job may do: {error}");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_rotation_reads_the_version_and_copies_it_back_with_a_new_key() {
    let Fixture { store, submitter, app } = fixture(false).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let before = store.versions.lock().unwrap().get("a.jpg").expect("the version is there").user_defined.clone();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("the version is rewritten with a new key");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["a.jpg?v-1".to_string()], "the version is read once, by the id the walk listed");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "the rotation writes the version once, in place");
    let (destination, written, destination_options) = &copies[0];
    assert_eq!(destination, "a.jpg", "the copy replaces the object it came from");
    assert_eq!(destination_options.version_id, "v-1", "the new copy keeps the version id");
    assert!(written.key_rotation, "the store is told this is a key rotation, not a new object");
    assert!(written.metadata_only, "the data of a modern version is not read again");
    assert!(crypto::S3.is_encrypted(&written.user_defined), "the version is still SSE-S3");
    assert_ne!(written.user_defined.get(crypto::META_SEALED_KEY_S3), before.get(crypto::META_SEALED_KEY_S3), "the object key is sealed again, with a fresh seal");
}

#[tokio::test]
async fn a_version_whose_data_is_sealed_the_old_way_is_read_and_written_again() {
    let Fixture { store, submitter, app } = fixture(true).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("the data of a legacy version is encrypted again");

    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload of a legacy version has to be read");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1);
    let (_, written, _) = &copies[0];
    assert!(!written.metadata_only, "the payload changed, so this is not a metadata-only write");
    assert!(written.key_rotation);
    assert!(written.put_obj_reader.is_some(), "the re-encrypted payload travels with the copy");
    assert!(crypto::S3.is_encrypted(&written.user_defined));
}

#[tokio::test]
async fn a_store_that_refuses_the_copy_ends_the_rotation_with_that_error() {
    let Fixture { store, submitter, app } = fixture(false).await;
    store.bad_copies.lock().unwrap().insert("a.jpg".to_string());
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert_eq!(error.to_string(), "the store refused the copy", "the write failure is reported as it is: {error}");
}

#[tokio::test]
async fn a_version_that_cannot_be_read_never_reaches_the_rewrite() {
    let Fixture { store, submitter, app } = fixture(false).await;
    store.bad_infos.lock().unwrap().insert("a.jpg".to_string());
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert_eq!(error.to_string(), "the version cannot be read", "the rotation stops where the read stops: {error}");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_version_that_is_not_in_the_store_at_all_is_reported_as_missing() {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: false, version_suspended: false };
    let listed = ObjectInfo { name: "gone.jpg".to_string(), ..Default::default() };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert!(error.to_string().contains("gone.jpg"), "the walk listed a version the store no longer has: {error}");
    assert_eq!(*store.infos_read.lock().unwrap(), vec!["gone.jpg?".to_string()]);
}

// ---------------------------------------------------------------------------
// A deployment with several pools: the copy a rotation reads lives in one named pool.
// ---------------------------------------------------------------------------

use base64::Engine as _;
use crate::batch_rotate::batch_job_key_rotate_encryption::BatchJobKeyRotateEncryption;
use crate::{
    BatchRotatePools, PoolDecommissionControl, PoolInventory, PoolRebalanceControl, PoolRebalanceRunner, PoolStatus,
    PoolsHandle, PoolsMaintenance, RebalSaveOpts, StorageInfo, TierRemoteOwnership, TierRemoteTuple, NULL_VERSION_ID,
};
use std::sync::Mutex;

// The pool layer a key rotation can reach: it names the pool whose copy the rotation reads and takes the
// rewrite of that copy back to that same pool. Everything else the pool layer offers belongs to the
// administration, the listing and the tier crates, which a rotation never calls.
struct PoolLayer {
    merged: ObjectInfo,
    moving: bool,
    payload: Vec<u8>,
    /// The copy the pools layer names for a rotation: the version and the pool that holds it.
    read: Option<(ObjectInfo, i64)>,
    opened: Mutex<Vec<(usize, String, String, ObjectOptions)>>,
    rewritten: Mutex<Vec<(usize, String, String, ObjectInfo, ObjectOptions, ObjectOptions)>>,
}

// The pool layer of a bucket whose version has one copy, holding `payload` as its data.
fn pool_layer(payload: &[u8], moving: bool) -> Arc<PoolLayer> {
    pool_layer_reading(payload, moving, None)
}

// The same, naming the copy a rotation reads: the version as the pools see it and the pool that holds it.
fn pool_layer_reading(payload: &[u8], moving: bool, read: Option<(ObjectInfo, i64)>) -> Arc<PoolLayer> {
    Arc::new(PoolLayer {
        merged: ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() },
        moving,
        payload: payload.to_vec(),
        read,
        opened: Mutex::new(Vec::new()),
        rewritten: Mutex::new(Vec::new()),
    })
}

// The process state of a deployment that has a pool layer.
fn app_with_pools(pools: &Arc<PoolLayer>) -> &'static AppState {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    app.infra.pools.svc_set(Some(Arc::clone(pools) as Arc<dyn PoolsHandle>));
    app
}

s3lite_service_core::impl_hub_any!(PoolLayer);

const NOT_ASKED_BY_A_ROTATION: &str = "a key rotation never asks this of the pool layer";

#[async_trait::async_trait]
impl PoolDecommissionControl for PoolLayer {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    fn is_decommission_running(&self) -> bool { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn status(&self, _: &Ctx, _: i32) -> Result<PoolStatus> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

#[async_trait::async_trait]
impl PoolRebalanceControl for PoolLayer {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn is_rebalance_started(&self, _: &Ctx) -> bool { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    fn stop_rebalance(&self) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: RebalSaveOpts) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

#[async_trait::async_trait]
impl PoolInventory for PoolLayer {
    fn single_pool(&self) -> bool { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    fn pool_count(&self) -> usize { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn storage_info(&self, _: &Ctx, _: bool) -> StorageInfo { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    fn clear_upload_id(&self, _: &str) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    fn locate_drive(&self, _: &str) -> Option<(i32, i32, i32)> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

impl PoolRebalanceRunner for PoolLayer {
    fn start_rebalance(&self) { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

#[async_trait::async_trait]
impl TierRemoteOwnership for PoolLayer {
    async fn delete_tier_tuple(&self, _: &Ctx, _: &str, _: &str, _: TierRemoteTuple) -> Result<()> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

#[async_trait::async_trait]
impl PoolsMaintenance for PoolLayer {
    async fn delete_all(&self, _: &Ctx, _: &str, _: &str) { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn sweep_purged_markers(&self, _: &Ctx) { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn delete_bucket_on_peers(&self, _: &str) { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
    async fn load_prefix_usage(&self, _: &tokio_util::sync::CancellationToken, _: &str) -> Result<HashMap<String, u64>> { unreachable!("{NOT_ASKED_BY_A_ROTATION}") }
}

#[async_trait::async_trait]
impl BatchRotatePools for PoolLayer {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        Ok(self.merged.clone())
    }

    async fn batch_authoritative_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        Ok(self.merged.clone())
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        Ok(self.read.clone())
    }

    async fn open_pool_source(&self, pool: usize, bucket: &str, object: &str, options: ObjectOptions) -> Result<GetObjectReader> {
        self.opened.lock().unwrap().push((pool, bucket.to_string(), object.to_string(), options));
        let size = self.payload.len() as i64;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(self.payload.clone())),
            obj_info: ObjectInfo { name: object.to_string(), version_id: "v-1".to_string(), size, actual_size: Some(size), ..Default::default() },
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    fn pool_is_moving(&self, _: usize) -> bool { self.moving }

    async fn copy_in_pool(&self, pool: usize, bucket: &str, object: &str, src_info: ObjectInfo, src_opts: ObjectOptions, dst_opts: ObjectOptions) -> Result<()> {
        self.rewritten.lock().unwrap().push((pool, bucket.to_string(), object.to_string(), src_info, src_opts, dst_opts));
        Ok(())
    }
}

#[tokio::test]
async fn a_copy_in_a_pool_is_read_and_rewritten_in_that_same_pool() {
    let body = b"rotate me in a pool";
    let pools = pool_layer(body, false);
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

    rewrite.rewrite(&submitter, "a.jpg", current, 2).await.expect("the copy of pool 2 is rewritten in pool 2");

    let opened = pools.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1, "the payload of a legacy copy is opened from the pool that holds it");
    assert_eq!((opened[0].0, opened[0].1.as_str(), opened[0].2.as_str()), (2, "photos", "a.jpg"), "the pool named by the read is the pool that is opened, not the one the key routes to");
    assert_eq!(opened[0].3.version_id, "v-1", "the copy is addressed by the version that was listed");
    assert!(opened[0].3.no_audit_log, "a rotation reads a copy without writing an audit entry for it");
    let reads = store.reads.lock().unwrap().clone();
    assert!(reads.is_empty(), "the object layer is not asked for the payload of a pooled copy: {reads:?}");

    let written = pools.rewritten.lock().unwrap().clone();
    assert_eq!(written.len(), 1, "the rewrite is handed to the pool layer once");
    assert_eq!((written[0].0, written[0].1.as_str(), written[0].2.as_str()), (2, "photos", "a.jpg"), "the rewrite stays in the pool whose copy was read");
    assert!(written[0].3.key_rotation, "the pool is told this is the rotation of a key, not a new object");
    assert!(!written[0].3.metadata_only, "the payload of a legacy copy was encrypted again");
    assert!(written[0].3.put_obj_reader.is_some(), "the re-encrypted payload travels with the rewrite");
    assert_eq!(written[0].4.version_id, "v-1", "the source of the rewrite is the version that was read");
    assert_eq!(written[0].5.version_id, "v-1", "the rewrite keeps that version id");
    let copies = store.copies.lock().unwrap().clone();
    assert!(copies.is_empty(), "a pooled copy is never rewritten through the object layer: {} copies", copies.len());
}

#[tokio::test]
async fn a_pool_that_started_moving_after_the_read_is_left_to_a_later_run() {
    let body = b"rotate me";
    let pools = pool_layer(body, true);
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, 2).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ERR_BATCH_ROTATE_MOVING), "the pool state is checked again right before the write: {error}");
    assert_eq!(pools.opened.lock().unwrap().len(), 1, "the copy was opened before the pool was found to be moving");
    assert!(pools.rewritten.lock().unwrap().is_empty(), "nothing is written into a pool that is being moved");
    assert!(store.copies.lock().unwrap().is_empty(), "and nothing is written anywhere else either");
}

#[tokio::test]
async fn a_rotation_that_names_a_kms_key_re_seals_the_version_with_that_key() {
    let app = app_with(TestBatchPolicies::default());
    // A builtin KMS answers only for the id it was built with, so this server holds the key under its ARN.
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("arn:aws:kms:eu-west-1:1:key/batch-key", &[7u8; 32]).expect("a builtin KMS key named by its ARN")));
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let arn = BatchJobKeyRotateV1 {
        bucket: "photos".to_string(),
        encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "arn:aws:kms:eu-west-1:1:key/batch-key".to_string(), context },
        ..Default::default()
    };
    let rewrite = ObjectRewrite { rotate: &arn, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };

    let encryption = rewrite.new_encryption().await.expect("the builtin KMS answers for the key the job names");
    assert!(encryption.kms_target, "an SSE-KMS target seals the object key with the KMS");
    assert_eq!(encryption.key_id, "eu-west-1:1:key/batch-key", "the ARN prefix is dropped from the id stored with the version");
    assert_eq!(encryption.context.0.get("team").map(String::as_str), Some("blue"), "the context of the job becomes the associated data of the new key");
    assert!(encryption.replace_context, "a job that names a context replaces the one the version has");

    let bare = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), ..Default::default() }, ..Default::default() };
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key named by its id")));
    let bare = ObjectRewrite { rotate: &bare, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };
    let encryption = bare.new_encryption().await.expect("a bare key id is a key id");
    assert_eq!(encryption.key_id, "batch-key", "a key id without the ARN prefix is kept as it is");
    assert!(encryption.context.0.is_empty(), "a job that names no context keeps the one the version has");
    assert!(!encryption.replace_context);
}

#[tokio::test]
async fn the_version_a_re_encrypted_copy_is_written_under_follows_the_versioning_of_its_bucket() {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let body = b"rotate me";

    for (versioned, suspended, expected) in [(true, false, NULL_VERSION_ID), (false, true, NULL_VERSION_ID), (false, false, "")] {
        let store = Arc::new(BatchObjects::default());
        store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());
        let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned, version_suspended: suspended };
        let current = ObjectInfo { name: "a.jpg".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

        rewrite.rewrite(&submitter, "a.jpg", current, -1).await.unwrap_or_else(|error| panic!("a legacy version with no version id of its own is re-encrypted and written back: {error}"));

        let copies = store.copies.lock().unwrap().clone();
        assert_eq!(copies.len(), 1, "the copy is written once");
        assert_eq!(copies[0].2.version_id, expected, "a versioned bucket (versioned:{versioned}, suspended:{suspended}) writes the copy of a key with no version id under {:?}", copies[0].2.version_id);
    }
}

#[tokio::test]
async fn a_version_no_pool_names_is_read_and_rewritten_by_the_object_layer_although_a_pool_layer_is_there() {
    // `batch_rotate_read` hands back pool -1 when the pool layer has no copy of the version to read (see
    // batch_rotate_tests). The rotation then works on the merged version through the object layer.
    let body = b"rotate me outside a pool";
    let pools = pool_layer(body, false);
    let app = app_with_pools(&pools);
    let sealed = sealed_metadata(app, "a.jpg", body, &crypto::S3, "", kms::Context::default()).await;
    let store = Arc::new(BatchObjects::default());
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), user_defined: sealed, legacy: true, ..Default::default() };
    store.versions.lock().unwrap().insert("a.jpg".to_string(), current.clone());
    store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());

    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect("the object layer answers for a version no pool holds");

    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload of the legacy copy is opened through the object layer");
    assert!(pools.opened.lock().unwrap().is_empty(), "no pool is opened for a copy it does not name");
    let copies = store.copies.lock().unwrap().clone();
    assert_eq!(copies.len(), 1, "the rewrite goes back the same way the read came");
    assert!(pools.rewritten.lock().unwrap().is_empty(), "nothing is written into a pool for this version");
    assert!(!copies[0].1.metadata_only && copies[0].1.key_rotation, "the data of the copy was encrypted again");
}

#[tokio::test]
async fn the_run_of_a_rotation_rewrites_the_copy_the_pools_layer_names() {
    let body = b"rotate me in pool 3";
    let pooled = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };
    let pools = pool_layer_reading(body, false, Some((pooled, 3)));
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };

    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("a run reads the copy the pools name and rewrites it there");

    let opened = pools.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1, "the payload is opened from the pool the read named");
    assert_eq!((opened[0].0, opened[0].1.as_str(), opened[0].2.as_str()), (3, "photos", "a.jpg"), "the pool that holds the copy is opened, not the one the routing of the key returns");
    assert!(opened[0].3.no_audit_log, "the copy of a run is read without an audit entry");
    let written = pools.rewritten.lock().unwrap().clone();
    assert_eq!(written.len(), 1, "the rewrite goes back into the pool whose copy was read");
    assert_eq!((written[0].0, written[0].3.key_rotation), (3, true), "the pool is told the copy of pool 3 is a rotated key");
    assert!(store.reads.lock().unwrap().is_empty() && store.infos_read.lock().unwrap().is_empty(), "the pools answered the read, so the object layer was never asked: {:?} {:?}", store.reads.lock().unwrap(), store.infos_read.lock().unwrap());
}

#[tokio::test]
async fn a_legacy_version_whose_payload_cannot_be_read_is_never_written_again() {
    let Fixture { store, submitter, app } = fixture(true).await;
    store.bad_reads.lock().unwrap().insert("a.jpg".to_string());
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a payload that cannot be opened cannot be encrypted again");
    assert_eq!(error.to_string(), "metadata read failed", "the read of the payload is what failed: {error}");
    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload was opened once");
    assert!(store.copies.lock().unwrap().is_empty(), "nothing is written for a version whose payload could not be read");
}

#[tokio::test]
async fn an_sse_kms_rotation_that_cannot_read_the_context_of_a_version_leaves_it_alone() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: true, versioned: false, version_suspended: false };
    let encryption = rewrite.new_encryption().await.expect("a job that names no key keeps the one the version has");
    let mut plan = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo { name: "a.jpg".to_string(), ..Default::default() }, pool: -1, encryption };

    let error = rewrite.reencrypt_data(&mut plan).await.expect_err("an SSE-KMS rotation keeps the context stored with the version, and this version stores no encryption metadata at all");
    assert!(!error.to_string().is_empty(), "the stored metadata says what it is missing: {error}");
    assert!(store.reads.lock().unwrap().is_empty(), "the payload of a version whose context cannot be read is never opened");
}

#[tokio::test]
async fn a_metadata_rotation_a_deployment_without_a_kms_cannot_finish_is_reported() {
    let Fixture { store, submitter, app } = fixture(false).await;
    *app.cells.cfg.kms.write() = None;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("without a KMS the server cannot re-seal the key of a version");
    assert!(s3lite_errkit::has(&error, &crate::EncryptionError::KMSNotConfigured), "the missing KMS is what the rotation reports: {error}");
    assert!(store.copies.lock().unwrap().is_empty(), "a version whose metadata cannot be rotated is not written again");
}

#[tokio::test]
async fn a_rewrite_that_cannot_resolve_the_identity_that_submitted_the_job_touches_nothing() {
    let Fixture { store, mut submitter, app } = fixture(false).await;
    submitter.version = 999;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a job kept in a submitter format this server does not know acts as nobody");
    assert!(error.to_string().contains("unsupported batch job submitter version 999"), "the job is told to submit again: {error}");
    assert!(store.reads.lock().unwrap().is_empty() && store.copies.lock().unwrap().is_empty(), "an unresolved submitter reads and writes nothing");
}

#[tokio::test]
async fn a_rotation_naming_a_key_whose_context_is_not_a_stored_map_is_refused() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() }, ..Default::default() };
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };

    let error = match rewrite.new_encryption().await {
        Ok(_) => panic!("the context of a job is stored base64 encoded, so it has to decode"),
        Err(error) => error,
    };
    assert!(!error.to_string().is_empty(), "the decode error is what the worker is told: {error}");
}

#[tokio::test]
async fn a_rotation_whose_new_key_is_refused_never_opens_the_payload_of_a_version() {
    let Fixture { store, submitter, app } = fixture(true).await;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");
    let rotate = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() }, ..Default::default() };

    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a plan without a usable new key is never built");
    assert!(!error.to_string().is_empty(), "the refusal of the key is what the worker reports: {error}");
    assert!(store.reads.lock().unwrap().is_empty() && store.copies.lock().unwrap().is_empty(), "a refused key reads and writes nothing at all");
}
