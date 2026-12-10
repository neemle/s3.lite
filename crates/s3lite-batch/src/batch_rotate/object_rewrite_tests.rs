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

#[path = "object_rewrite_tests/version_rotation_tests.rs"]
mod version_rotation_tests;
#[path = "object_rewrite_tests/rotation_version_tests.rs"]
mod rotation_version_tests;
