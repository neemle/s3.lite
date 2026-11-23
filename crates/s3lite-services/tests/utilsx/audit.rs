//! The audit entry of internal activity (decommission, rebalance, heal): what a target receives for it, and that nothing is
//! built while there is no target.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::logger::audit::Entry;
use anyhow::anyhow;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::deliver_entry;
use s3lite_service_core::cmd::{AppState, AuditLogOptions, BucketMetadataStore, audit_log_internal};
use s3lite_service_core::cmd::hub_ports::{
    NotificationRules, PoolDecommissionControl, RemoteTargetAdministration,
    SiteReplicationDiagnostics,
};
use s3lite_types::cmd::endpoint;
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
use s3lite_services::internal::logger::target::loggertypes::{TargetStats, TargetType, TARGET_HTTP};
use s3lite_services::internal::logger::{self, LogSink, AUDIT_TARGETS};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// An audit target that keeps the entries it is given.
#[derive(Default)]
struct Capture {
    entries: Mutex<Vec<Entry>>,
}

#[async_trait]
impl LogSink for Capture {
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

/// The audit targets are process wide: the tests of this binary that use them run one after the other.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn captured_by<Run: FnOnce()>(run: Run) -> Vec<Entry> {
    let _serial = SERIAL.lock().await;
    let capture = Arc::new(Capture::default());
    AUDIT_TARGETS.set(vec![capture.clone()]);
    run();
    AUDIT_TARGETS.set(Vec::new());
    let entries = capture.entries.lock().unwrap().clone();
    entries
}

fn node() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("deployment-9".to_string())));
    app
}

#[tokio::test(flavor = "multi_thread")]
async fn the_activity_of_a_subsystem_is_audited_with_its_event_object_and_tags() {
    let app = node();
    let options = AuditLogOptions {
        event: "decommission".to_string(),
        api_name: "DecomMetaRename".to_string(),
        status: "success".to_string(),
        bucket: "photos".to_string(),
        object: "2024/a.jpg".to_string(),
        version_id: "v-1".to_string(),
        error: "no error".to_string(),
        tags: HashMap::from([("pool".to_string(), "1".to_string()), ("set".to_string(), "3".to_string())]),
    };
    let entries = captured_by(|| audit_log_internal(app.host_ports(), &Ctx::background(), options)).await;
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!((entry.trigger.as_str(), entry.event.as_str(), entry.error.as_str()), ("decommission", "decommission", "no error"));
    assert_eq!((entry.api.name.as_str(), entry.api.bucket.as_str(), entry.api.status.as_str()), ("DecomMetaRename", "photos", "success"));
    assert_eq!(entry.api.objects.len(), 1);
    assert_eq!((entry.api.objects[0].object_name.as_str(), entry.api.objects[0].version_id.as_str()), ("2024/a.jpg", "v-1"));
    assert_eq!(entry.deployment_id, "deployment-9");
    assert_eq!(entry.tags.len(), 2);
    assert_eq!(entry.tags["pool"], serde_json::json!("1"));
    assert_eq!(entry.tags["set"], serde_json::json!("3"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_audited_activity_without_tags_carries_an_empty_tag_map() {
    let app = node();
    let entries = captured_by(|| audit_log_internal(app.host_ports(), &Ctx::background(), AuditLogOptions { event: "heal".to_string(), ..Default::default() })).await;
    assert_eq!(entries.len(), 1);
    assert!(entries[0].tags.is_empty());
    assert_eq!(entries[0].api.objects.len(), 1, "the object of the call is listed even when it is empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_audit_target_an_activity_is_not_audited() {
    let _serial = SERIAL.lock().await;
    AUDIT_TARGETS.set(Vec::new());
    assert!(logger::audit_targets().is_empty());
    audit_log_internal(node().host_ports(), &Ctx::background(), AuditLogOptions { event: "nowhere".to_string(), ..Default::default() });
}
