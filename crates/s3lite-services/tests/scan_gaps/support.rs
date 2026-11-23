//! What the tests of the scanner share: scans of the whole namespace, lifecycle documents, the capture of the tasks the
//! scanner hands to the expiry and transition workers, and the capture of the audit entries it writes.
use anyhow::anyhow;
use crate::prelude::xml;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_bucket_meta::BucketMetadataSys;
use s3lite_bucket_meta::ports_impl::concrete_bucket_metadata_sys;
use s3lite_ilm::{
    ExpiryOp, ExpiryOpMsg, ExpiryState, ExpiryStats, ExpiryTask, NoncurrentVersionsTask,
    TransitionState, TransitionTask, transition_object,
};
use s3lite_ilm::bucket_lifecycle::new_transition_state;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_pools::{HealingTrackerPersist, deliver_entry};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_service_core::cmd::{
    BucketConfigUpdates, BucketMetadataStore, BucketVersioningQueries, ObjectDeleter, condition,
    tier,
};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_service_core::internal::event;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::{CloudTier, TierSlot, WarmBackendGCS};
use s3lite_types::cmd::{ObjectInfo, endpoint};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::reloc::ilm::{LC_EVENT_SRC_SCANNER, new_lifecycle_audit_event};
use s3lite_xl_storage::host::XlStorageHost;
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
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::logger::audit::Entry;
use s3lite_services::admin_types::{self, HealScanMode};
use s3lite_services::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use s3lite_services::internal::logger::{AUDIT_TARGETS, LogSink};
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

pub const BUCKET: &str = "scanned";
pub const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

pub fn days_ago(days: i64) -> Timestamp {
    Timestamp(chrono::Utc::now() - chrono::Duration::days(days))
}

/// One scan of the namespace: the last usage report.
pub async fn scan(server: &TestServer, cycle: u32, mode: HealScanMode) -> DataUsageInfo {
    let (sender, mut receiver) = mpsc::channel::<DataUsageInfo>(64);
    let objects = server.objects();
    let run = async { objects.ns_scanner(&Ctx::background(), sender, cycle, mode).await };
    let collect = async {
        let mut last = None;
        while let Some(info) = receiver.recv().await {
            last = Some(info);
        }
        last
    };
    let (result, last) = tokio::join!(run, collect);
    result.expect("the scan");
    last.expect("a usage report")
}

pub async fn normal_scan(server: &TestServer) -> DataUsageInfo {
    scan(server, 1, admin_types::HEAL_NORMAL_SCAN).await
}

pub fn metadata_of(server: &TestServer) -> Arc<BucketMetadataSys> {
    concrete_bucket_metadata_sys(&server.app.buckets.bucket_metadata_sys)
}

/// The rules (the `Rule` elements) become the lifecycle configuration of the bucket.
pub async fn set_lifecycle(server: &TestServer, bucket: &str, rules: &str) {
    let xml = format!("<LifecycleConfiguration xmlns=\"{NS}\">{rules}</LifecycleConfiguration>");
    metadata_of(server).update(&Ctx::background(), bucket, "lifecycle.xml", xml.into_bytes()).await.expect("lifecycle configuration");
}

/// Versioning is enabled on the bucket.
pub async fn enable_versioning(server: &TestServer, bucket: &str) {
    let xml = format!("<VersioningConfiguration xmlns=\"{NS}\"><Status>Enabled</Status></VersioningConfiguration>");
    metadata_of(server).update(&Ctx::background(), bucket, "versioning.xml", xml.into_bytes()).await.expect("versioning");
}

/// A version of the object written `age` days ago.
pub async fn put_at(server: &TestServer, bucket: &str, object: &str, age: i64, data: &[u8]) -> ObjectInfo {
    let versioned = server.app.buckets.bucket_versioning_sys.enabled(bucket).await;
    server.put_object_with(bucket, object, data, ObjectOptions { m_time: days_ago(age), versioned, ..Default::default() }).await
}

/// A delete marker on the object, written `age` days ago.
pub async fn delete_marker_at(server: &TestServer, bucket: &str, object: &str, age: i64) -> ObjectInfo {
    let options = ObjectOptions { versioned: true, m_time: days_ago(age), ..Default::default() };
    let marker = ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), bucket, object, options).await.expect("a delete marker");
    assert!(marker.delete_marker);
    marker
}

/// What the scanner handed to the expiry workers.
#[derive(Default)]
pub struct Queued {
    pub expire: Vec<ExpiryTask>,
    pub noncurrent: Vec<NoncurrentVersionsTask>,
}

impl Queued {
    /// The distinct (name, version, action) of the objects queued for expiry (every drive of the set scans an object).
    pub fn expired(&self) -> std::collections::BTreeSet<(String, String, i32)> {
        self.expire.iter().map(|task| (task.obj_info.name.clone(), task.obj_info.version_id.clone(), task.event.action.0 as i32)).collect()
    }

    /// The distinct (name, version) of the noncurrent versions queued for removal.
    pub fn noncurrent_versions(&self) -> std::collections::BTreeSet<(String, String)> {
        self.noncurrent.iter().flat_map(|task| task.versions.iter().map(|version| (version.object_v.object_name.clone(), version.object_v.version_id.clone()))).collect()
    }
}

/// The queues of the expiry and the transition workers of the server, taken over by the test: nothing runs the tasks.
pub struct Workers {
    expiry: mpsc::Receiver<ExpiryOpMsg>,
    pub transitions: Arc<TransitionState>,
}

pub fn take_over_workers(server: &TestServer) -> Workers {
    let (sender, expiry) = mpsc::channel::<ExpiryOpMsg>(10_000);
    let state = Arc::new(ExpiryState {
        mu: parking_lot::RwLock::new(()),
        workers: parking_lot::RwLock::new(Some(Arc::new(vec![sender]))),
        ctx: Ctx::background(),
        obj_api: server.objects(),
        stats: ExpiryStats::default(),
        app: server.app,
    });
    server.app.ilm.set_expiry_state(state);
    let transitions = new_transition_state(Ctx::background(), server.app);
    server.app.ilm.set_transition_state(transitions.clone());
    Workers { expiry, transitions }
}

impl Workers {
    /// The tasks queued for expiry since the last call.
    pub fn expiry(&mut self) -> Queued {
        let mut queued = Queued::default();
        while let Ok(message) = self.expiry.try_recv() {
            let Some(operation) = message else { continue };
            if let Some(task) = operation.as_any().downcast_ref::<ExpiryTask>() {
                queued.expire.push(task.clone());
            } else if let Some(task) = operation.as_any().downcast_ref::<NoncurrentVersionsTask>() {
                queued.noncurrent.push(task.clone());
            }
        }
        queued
    }

    /// The tasks queued for transition since the last call.
    pub async fn transitions(&self) -> Vec<TransitionTask> {
        let mut receiver = self.transitions.transition_ch_rx.lock().await;
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }
}

/// A tier named `WARM` that keeps its data in memory.
pub fn warm_tier(server: &TestServer) -> Arc<object_store::memory::InMemory> {
    let store = Arc::new(object_store::memory::InMemory::new());
    let tier = CloudTier { store: store.clone(), bucket: "tier".into(), prefix: "p".into(), storage_class: String::new() };
    let manager = server.app.tiers.tier_config_mgr.concrete_manager();
    manager.drivercache.write().insert("WARM".to_string(), Arc::new(WarmBackendGCS { tier }));
    manager.tiers.write().insert("WARM".to_string(), admin_types::TierConfig { name: "WARM".into(), ..Default::default() });
    store
}

/// The version moves to the tier `WARM` the way the transition worker does it.
pub async fn transition_to_warm(server: &TestServer, version: &ObjectInfo) {
    let event = s3lite_services::internal::bucket::lifecycle::Event {
        action: s3lite_services::internal::bucket::lifecycle::TRANSITION_ACTION,
        storage_class: "WARM".into(),
        ..Default::default()
    };
    transition_object(server.app, &Ctx::background(), server.objects(), version, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, event)).await.expect("transition");
}

/// Waits (at most a minute) until the condition holds: the workers behind the scanner carry the tasks out.
pub async fn eventually(what: &str, mut condition: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while !condition().await {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

/// The audit entries of the run (the audit targets are process wide: the runs that capture them take turns).
pub async fn audited<Output>(run: impl std::future::Future<Output = Output>) -> (Output, Vec<Entry>) {
    audited_until(run, |_| true).await
}

/// The audit entries of the run, and of the time after it until the entries satisfy the condition (at most ten seconds).
pub async fn audited_until<Output>(run: impl std::future::Future<Output = Output>, until: impl Fn(&[Entry]) -> bool) -> (Output, Vec<Entry>) {
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _serial = SERIAL.lock().await;
    let capture = Arc::new(AuditCapture::default());
    AUDIT_TARGETS.set(vec![capture.clone()]);
    let output = run.await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !until(&capture.entries.lock().unwrap()) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    AUDIT_TARGETS.set(Vec::new());
    let entries = capture.entries.lock().unwrap().clone();
    (output, entries)
}

#[derive(Default)]
struct AuditCapture {
    entries: Mutex<Vec<Entry>>,
}

#[async_trait]
impl LogSink for AuditCapture {
    fn string(&self) -> String {
        "capture".to_string()
    }

    fn endpoint(&self) -> String {
        "memory".to_string()
    }

    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn std::any::Any) -> anyhow::Result<()> {
        if let Some(entry) = entry.downcast_ref::<Entry>() {
            self.entries.lock().unwrap().push(entry.clone());
        }
        Ok(())
    }

    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
