//! The audit event of a deleted dangling object: it is only built when someone listens, and it
//! names the version that was removed together with the tags of the check.
use crate::admin_types::logger::audit::Entry;
use crate::erasure_object::audit_dangling_object_deletion;
use crate::internal::logger;
use crate::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use crate::prelude::Result;
use crate::restore_generation_tests::{erasure_set, missing_version};
use s3lite_ctx::Ctx;
use std::{any::Any, collections::HashMap, sync::{Arc, Mutex}};

/// The audit target registry is process wide, so the tests that add a sink to it run one at a time.
pub(crate) static AUDIT_REGISTRY: Mutex<()> = Mutex::new(());

struct DanglingAuditSink {
    entries: Mutex<Vec<Entry>>,
}

#[async_trait::async_trait]
impl logger::Target for DanglingAuditSink {
    fn string(&self) -> String {
        "objects dangling audit recorder".into()
    }
    fn endpoint(&self) -> String {
        "memory://objects-dangling-audit".into()
    }
    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }
    async fn initialize(&self, _: &Ctx) -> Result<()> {
        Ok(())
    }
    fn is_online(&self, _: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {}
    fn deliver_entry(&self, _: &Ctx, entry: &dyn Any) -> Result<()> {
        if let Some(entry) = entry.downcast_ref::<Entry>()
            && entry.event == "DeleteDanglingObject"
            && entry.api.objects.iter().any(|object| object.version_id == "the-deleted-version")
        {
            self.entries.lock().unwrap().push(entry.clone());
        }
        Ok(())
    }
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[test]
fn a_dangling_deletion_is_audited_only_when_someone_listens() {
    let _registry = AUDIT_REGISTRY.lock().unwrap();
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let tags = HashMap::from([("set".to_string(), "3".to_string())]);

    assert!(logger::audit_targets().is_empty(), "no audit target may be registered while this test checks the silent case");
    audit_dangling_object_deletion(set.deps.host, "reports", "report.csv", "the-deleted-version", &tags);

    let sink = Arc::new(DanglingAuditSink { entries: Mutex::new(Vec::new()) });
    let target: Arc<dyn logger::Target> = sink.clone();
    assert!(logger::AUDIT_TARGETS.add_if_absent(target.clone()));
    let _remove_sink = scopeguard::guard(target, |own| {
        logger::AUDIT_TARGETS
            .mu
            .write()
            .retain(|target| !Arc::ptr_eq(target, &own));
    });

    audit_dangling_object_deletion(set.deps.host, "reports", "report.csv", "the-deleted-version", &tags);

    let entries = sink.entries.lock().unwrap();
    let [event] = entries.as_slice() else { panic!("exactly one audit for the deleted dangling object") };
    assert_eq!(event.event, "DeleteDanglingObject");
    assert_eq!(event.api.bucket, "reports");
    assert_eq!((event.api.objects[0].object_name.as_str(), event.api.objects[0].version_id.as_str()), ("report.csv", "the-deleted-version"), "the audit names the version that was removed");
    assert_eq!(event.tags.get("set").map(ToString::to_string).as_deref(), Some("\"3\""), "the tags of the dangling check travel with the event as JSON strings");
}
