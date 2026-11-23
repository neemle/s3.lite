//! What the tests share: a node of several pools and copies of an object written into chosen pools.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CheckPreconditionFn, MakeBucketOptions, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_services::cmd::ErasureServerPools;
use s3lite_testkit::drive_faults::{DriveFaults, DriveHook, Op, Rule};
use s3lite_testkit::services_server::{TestServer, reader_of};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const BUCKET: &str = "poolsgaps";
pub const DRIVES: usize = 4;
pub const V1: &str = "11111111-1111-4111-8111-111111111111";
pub const V2: &str = "22222222-2222-4222-8222-222222222222";
pub const V3: &str = "33333333-3333-4333-8333-333333333333";

pub struct Cluster {
    pub server: TestServer,
    pub faults: Arc<DriveFaults>,
    objects: Arc<dyn ObjectLayer>,
}

impl Cluster {
    /// A node with the given number of pools and a versioned bucket.
    pub async fn start(tag: &str, pool_count: usize) -> Cluster {
        Cluster::start_with(tag, pool_count, true).await
    }

    /// The same with a bucket that was never versioned.
    pub async fn start_unversioned(tag: &str, pool_count: usize) -> Cluster {
        Cluster::start_with(tag, pool_count, false).await
    }

    async fn start_with(tag: &str, pool_count: usize, versioned: bool) -> Cluster {
        let (server, faults) = TestServer::start_faulty_pools(tag, pool_count).await;
        server.make_bucket_with(BUCKET, MakeBucketOptions { versioning_enabled: versioned, ..Default::default() }).await;
        let objects = server.objects();
        Cluster { server, faults, objects }
    }

    pub fn objects(&self) -> &Arc<dyn ObjectLayer> {
        &self.objects
    }

    pub fn pools(&self) -> &ErasureServerPools {
        self.objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools")
    }

    pub fn drive_paths(&self) -> Vec<String> {
        self.server.app.cells.rt.endpoints.read().local_disks_paths()
    }

    /// Whether a drive of the pool keeps an entry of the object.
    pub fn has_entry(&self, pool: usize, object: &str) -> bool {
        self.drive_paths()[pool * DRIVES..(pool + 1) * DRIVES].iter().any(|path| std::path::Path::new(path).join(BUCKET).join(object).join("xl.meta").exists())
    }

    /// The copy written `age` seconds ago: of two copies of a version, the one written later is the newer.
    pub fn ago(age: u64) -> Timestamp {
        Timestamp::now() - Duration::from_secs(age)
    }

    /// The options of a write of one version at the given age.
    pub fn version_options(version_id: &str, age: u64) -> ObjectOptions {
        ObjectOptions { versioned: true, version_id: version_id.to_string(), m_time: Cluster::ago(age), ..Default::default() }
    }

    /// Writes into one pool, bypassing the choice of the pool that the node makes for a write.
    pub async fn put_in(&self, pool: usize, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
        let mut reader = reader_of(data);
        self.pools().server_pools[pool].put_object(ObjectRef::new(BUCKET, object), &mut reader, options).await.expect("object in the pool")
    }

    /// A version of the object in one pool.
    pub async fn put_version(&self, pool: usize, object: &str, version_id: &str, age: u64) -> ObjectInfo {
        self.put_in(pool, object, &payload(1000 + (age % 997) as usize), Cluster::version_options(version_id, age)).await
    }

    /// An object of an unversioned write (the null version) in one pool.
    pub async fn put_null(&self, pool: usize, object: &str, age: u64) -> ObjectInfo {
        self.put_in(pool, object, &payload(1000 + (age % 997) as usize), ObjectOptions { m_time: Cluster::ago(age), ..Default::default() }).await
    }

    /// A delete marker on top of the versions of one pool.
    pub async fn marker_in(&self, pool: usize, object: &str, age: u64) -> ObjectInfo {
        let options = ObjectOptions { versioned: true, m_time: Cluster::ago(age), ..Default::default() };
        self.pools().server_pools[pool].delete_object(&Ctx::background(), BUCKET, object, options).await.expect("marker in the pool")
    }

    /// What one pool answers about a version (the latest one for an empty id).
    pub async fn get_in(&self, pool: usize, object: &str, version_id: &str) -> anyhow::Result<ObjectInfo> {
        let options = ObjectOptions { version_id: version_id.to_string(), ..Default::default() };
        self.pools().server_pools[pool].get_object_info(&Ctx::background(), BUCKET, object, options).await
    }

    pub async fn holds(&self, pool: usize, object: &str, version_id: &str) -> bool {
        self.get_in(pool, object, version_id).await.is_ok()
    }

    /// The delete of the object through the object layer, as a caller makes it.
    pub async fn delete(&self, object: &str, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        self.objects.delete_object(&Ctx::background(), BUCKET, object, options).await
    }

    /// What the node answers about a version (the latest one for an empty id).
    pub async fn info(&self, object: &str, version_id: &str) -> anyhow::Result<ObjectInfo> {
        let options = ObjectOptions { version_id: version_id.to_string(), ..Default::default() };
        self.objects.get_object_info(&Ctx::background(), BUCKET, object, options).await
    }

    /// Puts a lifecycle configuration on the bucket.
    pub async fn set_lifecycle(&self, document: &str) {
        let metadata = self.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        metadata.update(&Ctx::background(), BUCKET, s3lite_services::cmd::BUCKET_LIFECYCLE_CONFIG, document.as_bytes().to_vec()).await.expect("lifecycle configuration");
    }

    /// Every drive of the pool refuses the operation from now on.
    pub fn break_pool(&self, pool: usize, op: Op) {
        for drive in pool * DRIVES..(pool + 1) * DRIVES {
            self.faults.inject(Rule::failing(op, drive));
        }
    }
}

/// A lifecycle configuration that expires the noncurrent versions of every object a day after they were replaced.
pub fn expire_noncurrent_after_a_day(id: &str) -> String {
    format!(r#"<LifecycleConfiguration><Rule><ID>{id}</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>"#)
}

pub fn payload(length: usize) -> Vec<u8> {
    (0..length).map(|index| u8::try_from(index * 31 % 251).unwrap()).collect()
}

/// The options of a delete of one version.
pub fn delete_of(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

/// A condition of a delete; it records the version it is evaluated against and fails the delete when `fails` is set.
pub fn precondition(fails: bool) -> (CheckPreconditionFn, Arc<parking_lot::Mutex<Vec<ObjectInfo>>>) {
    let seen: Arc<parking_lot::Mutex<Vec<ObjectInfo>>> = Arc::default();
    let recorder = seen.clone();
    let check: CheckPreconditionFn = Arc::new(move |info: ObjectInfo| {
        recorder.lock().push(info);
        Box::pin(async move { fails })
    });
    (check, seen)
}

/// The metadata of an object under a retention that has not run out.
pub fn compliance_lock() -> std::collections::HashMap<String, String> {
    let until = Timestamp::now() + Duration::from_secs(3600);
    [("x-amz-object-lock-mode".to_string(), "COMPLIANCE".to_string()), ("x-amz-object-lock-retain-until-date".to_string(), until.to_rfc3339_nano())].into_iter().collect()
}

/// A hook that runs the action the first time that the condition holds.
pub fn once_when<Fut: Future<Output = ()> + Send + 'static>(condition: impl Fn() -> bool + Send + Sync + 'static, action: impl Fn() -> Fut + Send + Sync + 'static) -> DriveHook {
    let ran = Arc::new(AtomicBool::new(false));
    let (condition, action) = (Arc::new(condition), Arc::new(action));
    Arc::new(move |_drive| {
        let (ran, condition, action) = (ran.clone(), condition.clone(), action.clone());
        Box::pin(async move {
            if condition() && !ran.swap(true, Ordering::SeqCst) {
                action().await;
            }
        })
    })
}

/// A hook that runs the action the first time it is called.
pub fn once<Fut: Future<Output = ()> + Send + 'static>(action: impl Fn() -> Fut + Send + Sync + 'static) -> DriveHook {
    once_when(|| true, action)
}

/// Whether the pool holds the object on its first drive: the move of a version into it is committed.
pub fn committed_in(cluster: &Cluster, pool: usize, object: &str) -> impl Fn() -> bool + Send + Sync + 'static {
    let path = std::path::Path::new(&cluster.drive_paths()[pool * DRIVES]).join(BUCKET).join(object).join("xl.meta");
    move || path.exists()
}

/// A client deletes the version V1 of an object from the first pool.
pub async fn delete_v1_from_first_pool(pools: Arc<ErasureServerPools>, object: &'static str) {
    let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, ..Default::default() };
    pools.server_pools[0].delete_object(&Ctx::background(), BUCKET, object, options).await.expect("the client deletes the version");
}
