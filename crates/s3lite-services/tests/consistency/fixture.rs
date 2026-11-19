//! What the consistency tests share: a node of several pools, copies of an object written into chosen pools, and the
//! callbacks that a delete or a metadata change hands to the pools.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CheckPreconditionFn, EvalMetadataFn, EvalRetentionBypassFn, MakeBucketOptions, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_services::cmd::ErasureServerPools;
use s3lite_testkit::drive_faults::{DriveFaults, Op, Rule};
use s3lite_testkit::services_server::{TestServer, reader_of};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{MethodNotAllowed, ObjectInfo, ObjectLocked, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::replication::{ReplicateDecision, ReplicateTargetDecision};
use std::sync::Arc;
use std::time::Duration;

pub const BUCKET: &str = "consistency";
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
        self.server.app.rt.endpoints.read().local_disks_paths()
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

    /// A delete marker of a bucket whose versioning is suspended (the null version) on top of the versions of one pool.
    pub async fn null_marker_in(&self, pool: usize, object: &str, age: u64) -> ObjectInfo {
        let options = ObjectOptions { version_suspended: true, m_time: Cluster::ago(age), ..Default::default() };
        self.pools().server_pools[pool].delete_object(&Ctx::background(), BUCKET, object, options).await.expect("null marker in the pool")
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

    /// How many times a drive is asked for the operation while the action runs.
    pub async fn calls_during<Action: std::future::Future>(&self, drive: usize, op: Op, action: Action) -> usize {
        let before = self.faults.calls_on(drive, op);
        let _ = action.await;
        self.faults.calls_on(drive, op) - before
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

/// How a failure that a callback was handed reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Absent,
    NotFound,
    MethodNotAllowed,
    Other,
}

pub fn failure_of(failure: &Option<anyhow::Error>) -> Failure {
    match failure {
        None => Failure::Absent,
        Some(error) if s3lite_errkit::find::<_, ObjectNotFound>(error).is_some() || s3lite_errkit::find::<_, VersionNotFound>(error).is_some() => Failure::NotFound,
        Some(error) if s3lite_errkit::find::<_, MethodNotAllowed>(error).is_some() => Failure::MethodNotAllowed,
        Some(_) => Failure::Other,
    }
}

/// What a callback of a delete was handed with the version it judges.
#[derive(Clone)]
pub struct Judged {
    pub info: ObjectInfo,
    pub failure: Failure,
}

pub type Log = Arc<parking_lot::Mutex<Vec<Judged>>>;

/// A retention gate that records what it judges; it refuses with the lock error when `refuse` is set.
pub fn retention_gate(refuse: bool) -> (EvalRetentionBypassFn, Log) {
    let log = Log::default();
    let recorder = log.clone();
    let gate: EvalRetentionBypassFn = Arc::new(move |info: ObjectInfo, failure: Option<anyhow::Error>| {
        let recorder = recorder.clone();
        Box::pin(async move {
            let locked = ObjectLocked { bucket: BUCKET.to_string(), object: info.name.clone(), version_id: info.version_id.clone(), ..Default::default() };
            recorder.lock().push(Judged { info, failure: failure_of(&failure) });
            if refuse { Err(anyhow::Error::new(locked)) } else { Ok(()) }
        })
    });
    (gate, log)
}

/// A metadata callback that records what it judges and answers with the decision (and the error, when given).
pub fn metadata_gate(decision: ReplicateDecision, error: Option<&'static str>) -> (EvalMetadataFn, Log) {
    let log = Log::default();
    let recorder = log.clone();
    let callback: EvalMetadataFn = Arc::new(move |info: ObjectInfo, failure: Option<anyhow::Error>| {
        let (recorder, decision) = (recorder.clone(), decision.clone());
        Box::pin(async move {
            recorder.lock().push(Judged { info: info.clone(), failure: failure_of(&failure) });
            (info, decision, error.map(|message| anyhow::anyhow!(message)))
        })
    });
    (callback, log)
}

/// A decision that replicates to one target.
pub fn replication_to(arn: &str) -> ReplicateDecision {
    let mut decision = ReplicateDecision::default();
    decision.set(ReplicateTargetDecision { replicate: true, arn: arn.to_string(), ..Default::default() });
    decision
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
