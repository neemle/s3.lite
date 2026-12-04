//! The remote tier and the event notifier of a node whose drives are all in memory: the two slots of the process
//! state that a node fills at boot and that the lifecycle transition of a version reads. With them the pools layer
//! moves the bytes of a version to a tier in memory, so the tiered state a restore works on is reached in a unit test
//! without a tier, a server or a disk.
use crate::erasure_server_pool::pool_fixture_tests::{body_of, WRITABLE_BUCKET, WRITABLE_OBJECT};
use crate::internal::event;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;

/// The one tier the node is configured with.
pub(crate) const TIER_NAME: &str = "archive";
/// The version the remote tier answers for an object it accepted.
pub(crate) const REMOTE_VERSION: &str = "remote-revision-1";

type TierReader = Box<dyn tokio::io::AsyncRead + Unpin + Send>;

/// What one transition moved to the tier: the key the tier holds it under, the bytes, and the name of the object as
/// the transition kept it in the tier metadata.
#[derive(Clone)]
pub(crate) struct TierObject {
    pub(crate) key: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) name: String,
}

/// The remote tier of the node: it keeps what a transition uploaded, so a restore reads the same bytes back.
#[derive(Default)]
pub(crate) struct MemoryTier {
    objects: Mutex<Vec<TierObject>>,
    removed: Mutex<Vec<(String, String)>>,
    refusing: AtomicBool,
    refusing_removals: AtomicBool,
    version_losing: AtomicBool,
}

impl MemoryTier {
    /// What the tier holds now, in the order the uploads arrived.
    pub(crate) fn uploads(&self) -> Vec<TierObject> {
        self.objects.lock().unwrap().clone()
    }

    /// The copies a caller removed, in the order the removals arrived: the key and the version it named.
    pub(crate) fn removals(&self) -> Vec<(String, String)> {
        self.removed.lock().unwrap().clone()
    }

    /// Tells the tier to refuse to give a copy up, as a tier whose backend is unreachable does.
    pub(crate) fn refuse_removals(&self) {
        self.refusing_removals.store(true, Ordering::SeqCst);
    }

    /// Tells the tier to answer a removal that the remote version is gone, as a tier whose bucket lost its versions does.
    pub(crate) fn lose_versions(&self) {
        self.version_losing.store(true, Ordering::SeqCst);
    }

    /// Tells the tier to refuse a read, so a test can tell which copy of a restored version served it.
    pub(crate) fn refuse_reads(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }

    /// The bytes the tier holds under `key`.
    pub(crate) fn bytes_of(&self, key: &str) -> Vec<u8> {
        self.objects
            .lock()
            .unwrap()
            .iter()
            .find(|object| object.key == key)
            .map(|object| object.bytes.clone())
            .unwrap_or_default()
    }
}

#[async_trait::async_trait]
impl WarmBackend for MemoryTier {
    async fn put(&self, _: &str, _: TierReader, _: i64) -> Result<RemoteVersionID> {
        panic!("a transition uploads with its metadata")
    }

    async fn put_with_meta(&self, key: &str, mut reader: TierReader, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        assert_eq!(bytes.len() as i64, length, "the tier received the whole object");
        self.objects.lock().unwrap().push(TierObject { key: key.to_string(), bytes, name: metadata.get("name").cloned().unwrap_or_default() });
        Ok(RemoteVersionID(REMOTE_VERSION.to_string()))
    }

    async fn get_value(&self, key: &str, version: RemoteVersionID, options: WarmBackendGetOpts) -> Result<TierReader> {
        if self.refusing.load(Ordering::SeqCst) {
            return Err(anyhow!("the tier refuses to give its bytes back in this test"));
        }
        assert_eq!(version.0, REMOTE_VERSION, "the version the tier answered at upload is the one a restore reads back");
        let stored = self.objects.lock().unwrap();
        let object = stored.iter().find(|object| object.key == key).expect("the tiered object");
        let start = usize::try_from(options.start_offset).unwrap();
        let end = if options.length == 0 { object.bytes.len() } else { start + usize::try_from(options.length).unwrap() };
        Ok(Box::new(Cursor::new(object.bytes[start..end].to_vec())))
    }

    async fn remove_entries(&self, key: &str, version: RemoteVersionID) -> Result<()> {
        if self.refusing_removals.load(Ordering::SeqCst) {
            return Err(anyhow!("the tier refuses to give a copy up in this test"));
        }
        if self.version_losing.load(Ordering::SeqCst) {
            return Err(StorageError::FileVersionNotFound.into());
        }
        let mut stored = self.objects.lock().unwrap();
        let Some(position) = stored.iter().position(|object| object.key == key) else {
            return Err(StorageError::FileNotFound.into());
        };
        stored.remove(position);
        self.removed.lock().unwrap().push((key.to_string(), version.0));
        Ok(())
    }

    async fn in_use(&self) -> Result<bool> {
        panic!("this test does not ask the tier whether it is in use")
    }
}

/// The tier configuration manager and the event notifier of the node: the slots the transition reads, keeping the
/// events it sends so a test can tell what the node announced.
#[derive(Default)]
pub(crate) struct NodeTierServices {
    tier: Arc<MemoryTier>,
    events: Mutex<Vec<EventArgs>>,
}

s3lite_service_core::impl_hub_any!(NodeTierServices);

#[async_trait::async_trait]
impl TierLookup for NodeTierServices {
    fn empty(&self) -> bool {
        false
    }

    fn tier_type(&self, name: &str) -> String {
        if name == TIER_NAME { "s3".into() } else { "internal".into() }
    }

    fn list_tiers(&self) -> Vec<admin_types::TierConfig> {
        panic!("this test does not list the tiers")
    }

    fn is_tier_valid(&self, name: &str) -> bool {
        name == TIER_NAME
    }

    async fn get_driver(&self, _: &Ctx, name: &str) -> Result<Arc<dyn WarmBackend>> {
        if !self.is_tier_valid(name) {
            return Err(anyhow!("the node has no tier named {name}"));
        }
        Ok(self.tier.clone())
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for NodeTierServices {
    async fn add_entry(&self, _: &Ctx, _: admin_types::TierConfig, _: bool) -> Result<()> {
        panic!("this test does not change the tier configuration")
    }

    async fn edit(&self, _: &Ctx, _: &str, _: admin_types::TierCreds) -> Result<()> {
        panic!("this test does not change the tier configuration")
    }

    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> {
        panic!("this test does not change the tier configuration")
    }

    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> {
        panic!("this test does not verify a tier")
    }

    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("this test does not save the tier configuration")
    }
}

#[async_trait::async_trait]
impl TierConfigReloading for NodeTierServices {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("this test does not reload the tier configuration")
    }

    fn refreshed_at(&self) -> Timestamp {
        panic!("this test does not ask when the tier configuration was read")
    }

    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("this test does not start the tier configuration manager")
    }
}

impl NotificationTargets for NodeTierServices {
    fn target_list(&self) -> Arc<event::TargetList> {
        panic!("this test does not list the notification targets")
    }

    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        panic!("this test does not list the notification targets")
    }

    fn get_arn_list(&self) -> Vec<String> {
        panic!("this test does not list the notification targets")
    }

    fn init_bucket_targets(&self) -> Result<()> {
        panic!("this test does not start the notification workers")
    }
}

impl NotificationRules for NodeTierServices {
    fn set(&self, _: &str, _: &BucketMetadata) {
        panic!("this test does not change the notification rules")
    }

    fn add_rules_map(&self, _: &str, _: event::RulesMap) {
        panic!("this test does not change the notification rules")
    }

    fn remove_notification(&self, _: &str) {
        panic!("this test does not change the notification rules")
    }

    fn remove_all_bucket_targets(&self) {
        panic!("this test does not change the notification rules")
    }

    fn deliver_entry(&self, args: EventArgs) {
        self.events.lock().unwrap().push(args);
    }
}

/// The options of the lifecycle worker that queued the transition of the written version.
pub(crate) fn transition_options(info: &ObjectInfo, tier: &str) -> ObjectOptions {
    ObjectOptions { m_time: info.mod_time, transition: TransitionOptions { tier: tier.into(), e_tag: info.e_tag.clone(), ..Default::default() }, ..Default::default() }
}

/// Moves the content of a written version to the tier, as the lifecycle does: the version stays on the drives with its
/// tier fields, and the tier holds its bytes.
pub(crate) async fn tier_a_version(pools: &ErasureServerPools, bucket: &str, object: &str, written: &ObjectInfo) {
    pools.transition_object(&Ctx::background(), bucket, object, transition_options(written, TIER_NAME)).await.expect("the transition of the version to the tier");
}

/// The tier and the notifier of the node: the two slots of its process state, filled with the in-memory services.
pub(crate) fn install_tier_services(pools: &ErasureServerPools) -> Arc<MemoryTier> {
    let tier = Arc::new(MemoryTier::default());
    let services = Arc::new(NodeTierServices { tier: tier.clone(), events: Mutex::new(Vec::new()) });
    pools.deps.tiers.tier_config_mgr.svc_set(Some(services.clone()));
    pools.deps.notify.event_notifier.svc_set(Some(services));
    tier
}

/// A tiered version of a node of two pools that the decommission of the first one moved to the second: both pools hold the
/// version afterwards, and both name the one object the tier holds. `body` is the content of the version.
pub(crate) async fn tiered_version_held_by_both_pools(pools: &ErasureServerPools, body: &[u8]) -> ObjectInfo {
    let options = ObjectOptions { versioned: true, m_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() };
    let mut body = body_of(body);
    let written = pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    let tiered = pools.server_pools[0].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.unwrap();
    let file_info = FileInfo {
        volume: WRITABLE_BUCKET.into(),
        name: WRITABLE_OBJECT.into(),
        version_id: written.version_id.clone(),
        mod_time: written.mod_time,
        size: written.size,
        transition_status: tiered.transitioned_object.status.clone(),
        transition_tier: tiered.transitioned_object.tier.clone(),
        transitioned_obj_name: tiered.transitioned_object.name.clone(),
        transition_version_id: tiered.transitioned_object.version_id.clone(),
        ..Default::default()
    };
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[0].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;

    let moved = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), file_info, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() })
        .await;
    moved.expect("the version moves to the pool that stays");
    written
}
