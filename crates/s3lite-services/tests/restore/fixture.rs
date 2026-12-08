//! What the restore tests share: a node with a fake warm tier, transitioned objects and the two calls of a POST restore.
use s3lite_services::cmd::TierSlot;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions, ObjectRef, RestoreRequestStatus, TransitionOptions};
use s3lite_services::cmd::{RemoteVersionID, WarmBackend, WarmBackendGetOpts};
use s3lite_testkit::drive_faults::DriveFaults;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::AsyncRead;

pub const TIER: &str = "COLD";
pub const BUCKET: &str = "restore-bucket";

/// A warm tier in memory that can be told to misbehave.
#[derive(Default)]
pub struct FakeTier {
    objects: parking_lot::Mutex<HashMap<String, Vec<u8>>>,
    pub fail_get: AtomicBool,
    pub gets: AtomicUsize,
    pub extra_bytes: AtomicUsize,
    pub cut_bytes: AtomicUsize,
    /// Runs once, at the next download, before the tier answers.
    pub on_get: parking_lot::Mutex<Option<GetHook>>,
}

pub type GetHook = Arc<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync>;

impl FakeTier {
    pub fn stored(&self, name: &str) -> Option<Vec<u8>> {
        self.objects.lock().get(name).cloned()
    }

    pub fn forget_everything(&self) {
        self.objects.lock().clear();
    }
}

#[async_trait]
impl WarmBackend for FakeTier {
    async fn put(&self, object: &str, reader: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> anyhow::Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn put_with_meta(&self, object: &str, mut reader: Box<dyn AsyncRead + Unpin + Send>, _length: i64, _metadata: HashMap<String, String>) -> anyhow::Result<RemoteVersionID> {
        let mut body = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut body).await?;
        self.objects.lock().insert(object.to_string(), body);
        Ok(RemoteVersionID(String::new()))
    }

    async fn get_value(&self, object: &str, _version: RemoteVersionID, options: WarmBackendGetOpts) -> anyhow::Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        let hook = self.on_get.lock().take();
        if let Some(hook) = hook {
            hook().await;
        }
        if self.fail_get.load(Ordering::SeqCst) {
            anyhow::bail!("the tier is down");
        }
        let Some(mut body) = self.stored(object) else { return Err(s3lite_types::cmd::ObjectNotFound::default().into()) };
        body.truncate(body.len().saturating_sub(self.cut_bytes.load(Ordering::SeqCst)));
        body.extend(std::iter::repeat_n(7u8, self.extra_bytes.load(Ordering::SeqCst)));
        let start = usize::try_from(options.start_offset).unwrap_or(0).min(body.len());
        Ok(Box::new(std::io::Cursor::new(body.split_off(start))))
    }

    async fn remove_entries(&self, object: &str, _version: RemoteVersionID) -> anyhow::Result<()> {
        self.objects.lock().remove(object);
        Ok(())
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        Ok(!self.objects.lock().is_empty())
    }
}

/// A node whose tier `COLD` is the fake one, with the bucket made.
pub struct Node {
    pub server: TestServer,
    pub tier: Arc<FakeTier>,
    pub faults: Arc<DriveFaults>,
    pub versioned: bool,
}

impl Node {
    pub async fn start(tag: &str) -> Node {
        Node::start_with(tag, false, 1).await
    }

    /// The same over several pools.
    pub async fn start_pools(tag: &str, pool_count: usize) -> Node {
        Node::start_with(tag, false, pool_count).await
    }

    /// The same, with the bucket versioned.
    pub async fn start_versioned(tag: &str) -> Node {
        Node::start_with(tag, true, 1).await
    }

    async fn start_with(tag: &str, versioned: bool, pool_count: usize) -> Node {
        let (server, faults) = TestServer::start_faulty_pools(tag, pool_count).await;
        let options = s3lite_ports::cmd::MakeBucketOptions { versioning_enabled: versioned, ..Default::default() };
        server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("bucket");
        let tier = Arc::new(FakeTier::default());
        let driver: Arc<dyn WarmBackend> = tier.clone();
        server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().insert(TIER.to_string(), driver);
        Node { server, tier, faults, versioned }
    }

    /// An object on the pool `pool` of a node with several pools (the pool of a write is chosen by the free space).
    pub async fn transitioned_in_pool(&self, pool: usize) -> String {
        let paths = self.server.app.cells.rt.endpoints.read().local_disks_paths();
        for attempt in 0..40 {
            let name = format!("in-pool-{pool}-{attempt}");
            self.transitioned(&name, &payload(70_000)).await;
            if std::path::Path::new(&paths[pool * 4]).join(BUCKET).join(&name).exists() {
                return name;
            }
        }
        panic!("no object landed in pool {pool}");
    }

    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.server.objects()
    }

    /// The object as the object layer reports it now.
    pub async fn info(&self, object: &str) -> ObjectInfo {
        self.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("object info")
    }

    /// The object as the object layer reports it now, when it can report it.
    pub async fn try_info(&self, object: &str) -> Option<ObjectInfo> {
        self.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.ok()
    }

    /// The version of the object as the object layer reports it now.
    pub async fn info_of(&self, object: &str, version_id: &str) -> ObjectInfo {
        let options = ObjectOptions { version_id: version_id.to_string(), ..Default::default() };
        self.objects().get_object_info(&Ctx::background(), BUCKET, object, options).await.expect("object info")
    }

    /// An object that was written and moved to the tier.
    pub async fn transitioned(&self, object: &str, data: &[u8]) -> ObjectInfo {
        let options = ObjectOptions { versioned: self.versioned, ..Default::default() };
        let written = self.server.put_object_with(BUCKET, object, data, options).await;
        self.move_to_tier(object, &written).await
    }

    /// The written version, moved to the tier.
    pub async fn move_to_tier(&self, object: &str, written: &ObjectInfo) -> ObjectInfo {
        let options = ObjectOptions {
            version_id: written.version_id.clone(),
            versioned: self.versioned,
            m_time: written.mod_time,
            transition: TransitionOptions { tier: TIER.to_string(), e_tag: written.e_tag.clone(), ..Default::default() },
            ..Default::default()
        };
        self.objects().transition_object(&Ctx::background(), BUCKET, object, options).await.expect("transition");
        let info = self.info_of(object, &written.version_id).await;
        assert_eq!(info.transitioned_object.status, "complete");
        info
    }

    /// What the POST handler does first: marks the version ongoing.
    pub async fn post(&self, object: &str, days: i32) -> anyhow::Result<(RestoreRequestStatus, ObjectOptions)> {
        self.post_version(object, "", days).await
    }

    /// The same for one version of the object.
    pub async fn post_version(&self, object: &str, version_id: &str, days: i32) -> anyhow::Result<(RestoreRequestStatus, ObjectOptions)> {
        let info = self.info_of(object, version_id).await;
        let request = Arc::new(RestoreObjectRequest { days, ..Default::default() });
        let mut options = ObjectOptions { version_id: version_id.to_string(), versioned: self.versioned, ..Default::default() };
        options.transition.restore_request = Some(request);
        options.transition.restore_expiry = s3lite_bucket_rules::internal::bucket::lifecycle::expected_expiry_time(s3lite_time::Timestamp::now(), days as isize);
        let status = self.objects().restore_request(&Ctx::background(), ObjectRef::new(BUCKET, object), options.clone(), info).await?;
        Ok((status, options))
    }

    /// What the background task of the POST handler does: rehydrates the version the attempt names.
    pub async fn rehydrate(&self, object: &str, status: &RestoreRequestStatus, posted: &ObjectOptions) -> anyhow::Result<()> {
        let attempt = status.attempt.clone().expect("a new attempt");
        let transition = TransitionOptions {
            restore_request: posted.transition.restore_request.clone(),
            restore_expiry: posted.transition.restore_expiry,
            attempt: Some(Arc::new(attempt.clone())),
            owner: status.owner.clone(),
            restore_date: status.date.clone(),
            ..Default::default()
        };
        let options = ObjectOptions { transition, version_id: attempt.version_id, versioned: self.versioned, ..Default::default() };
        self.objects().restore_transitioned_object(&Ctx::background(), BUCKET, object, options).await
    }

    /// POST and the background task, as the handler runs them.
    pub async fn restore(&self, object: &str, days: i32) -> anyhow::Result<()> {
        let (status, posted) = self.post(object, days).await?;
        self.rehydrate(object, &status, &posted).await
    }

    /// What a direct caller of the object layer does: restores without a POST, no attempt and no owner.
    pub async fn restore_directly(&self, object: &str, version_id: &str, days: i32) -> anyhow::Result<()> {
        self.restore_directly_in(&Ctx::background(), object, version_id, days).await
    }

    /// The same for a caller that may give up.
    pub async fn restore_directly_in(&self, ctx: &Ctx, object: &str, version_id: &str, days: i32) -> anyhow::Result<()> {
        let mut transition = TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), ..Default::default() };
        transition.restore_expiry = s3lite_bucket_rules::internal::bucket::lifecycle::expected_expiry_time(s3lite_time::Timestamp::now(), days as isize);
        let options = ObjectOptions { transition, version_id: version_id.to_string(), versioned: self.versioned, ..Default::default() };
        self.objects().restore_transitioned_object(ctx, BUCKET, object, options).await
    }

    /// What the scanner does to a version: heals it.
    pub async fn heal(&self, object: &str) -> Option<anyhow::Error> {
        let options = s3lite_services::admin_types::HealOpts::default();
        self.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, object), "", options).await.1
    }

    /// Holds a lock of the object layer until the guard is released.
    pub async fn hold(&self, bucket: &str, object: &str, in_meta_bucket: bool) -> HeldLock {
        let objects = self.objects();
        let lock = if in_meta_bucket { objects.new_ns_lock(objects.sys_dirs().meta(), &[object]) } else { objects.new_object_ns_lock(bucket, object) };
        let timeout = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(std::time::Duration::from_secs(30), std::time::Duration::from_secs(30));
        let context = lock.get_lock(&Ctx::background(), &timeout).await.expect("lock");
        HeldLock { lock, context: Some(context) }
    }

    /// The content of the object read through the object layer.
    pub async fn read_all(&self, object: &str) -> Vec<u8> {
        let request = s3lite_ports::ports::object::ReadRequest { rs: None, headers: Default::default() };
        let mut reader = self.objects().get_object_n_info(&Ctx::background(), ObjectRef::new(BUCKET, object), request, ObjectOptions::default()).await.expect("reader");
        let mut body = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut body).await.expect("body");
        reader.close().expect("the read lock is released");
        body
    }
}

pub fn payload(length: usize) -> Vec<u8> {
    (0..length).map(|index| u8::try_from(index * 31 % 251).unwrap()).collect()
}

/// Polls until the check holds (background work of the node, such as clearing a marker, takes a moment).
pub async fn eventually<Check, Pending>(what: &str, mut check: Check)
where
    Check: FnMut() -> Pending,
    Pending: std::future::Future<Output = bool>,
{
    for _ in 0..100 {
        if check().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("not reached within ten seconds: {what}");
}

/// Whether the version carries the expiry of a restored copy.
pub fn has_restored_copy(info: &ObjectInfo) -> bool {
    !s3lite_msgp::time_is_wire_zero(&info.restore_expires)
}

/// A lock that a test holds against the restore.
pub struct HeldLock {
    lock: Arc<dyn s3lite_ports::ports::locking::RWLocker>,
    context: Option<s3lite_types::reloc::locking::LockContext>,
}

impl HeldLock {
    pub fn release(mut self) {
        if let Some(context) = self.context.take() {
            self.lock.unlock_exclusive(context);
        }
    }
}

/// A hook that rewrites the entry of the object `o` on the drive it runs on.
pub fn rewrite_entry(change: impl Fn(&mut s3lite_types::cmd::FileInfo) + Send + Sync + 'static) -> s3lite_testkit::drive_faults::DriveHook {
    use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
    let change = Arc::new(change);
    Arc::new(move |drive| {
        let change = change.clone();
        Box::pin(async move {
            let context = Ctx::background();
            let location = VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET, "o"), version_id: String::new() };
            let mut file_info = drive.read_version(&context, location, s3lite_types::reloc::xl_consts::ReadOptions::default()).await.expect("version");
            change(&mut file_info);
            drive.write_metadata(&context, String::new(), StoragePath::new(BUCKET, "o"), file_info).await.expect("rewritten");
        })
    })
}
