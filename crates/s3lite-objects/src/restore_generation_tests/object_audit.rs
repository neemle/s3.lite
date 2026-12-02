use super::*;
use crate::admin_types::logger::audit::Entry;
use crate::internal::logger;
use crate::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use crate::prelude::Result;
use s3lite_ports::ports::object::ObjectRef;
use std::{any::Any, sync::Mutex};

pub(super) struct AuditSink {
    pub(super) version_id: String,
    pub(super) entries: Mutex<Vec<Entry>>,
}

impl AuditSink {
    pub(super) fn recording(version_id: String) -> Self {
        Self { version_id, entries: Mutex::new(Vec::new()) }
    }

    /// The audit events this sink kept, in the order they arrived.
    pub(super) fn recorded(&self) -> Vec<Entry> {
        self.entries.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl logger::Target for AuditSink {
    fn string(&self) -> String {
        "objects audit recorder".into()
    }
    fn endpoint(&self) -> String {
        "memory://objects-audit".into()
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
            && entry
                .api
                .objects
                .iter()
                .any(|object| object.version_id == self.version_id)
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

#[tokio::test]
async fn an_audit_records_the_set_and_the_unrepaired_critical_shards() {
    let _registry = crate::erasure_object::info_version_dangling_audit_tests::AUDIT_REGISTRY.lock().unwrap();
    let (mut set, _) = object_healing::set_with_endpoints();
    set.pool_index = 1;
    set.set_index = 2;
    let requested = uuid::Uuid::new_v4().to_string();
    let audit = Arc::new(AuditSink {
        version_id: requested.clone(),
        entries: Mutex::new(Vec::new()),
    });
    let target: Arc<dyn logger::Target> = audit.clone();
    assert!(logger::AUDIT_TARGETS.add_if_absent(target.clone()));
    let _remove_sink = scopeguard::guard(target, |own| {
        logger::AUDIT_TARGETS
            .mu
            .write()
            .retain(|target| !Arc::ptr_eq(target, &own));
    });

    let object = ObjectRef::new("reports", "audit-report.csv");
    let origin = logger::RequestOrigin {
        api: "Heal",
        ..Default::default()
    };
    let request = logger::new_req_info(&origin, object.bucket, object.object);
    let ctx = logger::set_req_info(&Ctx::background(), request);
    audit_object_erasure_set(&ctx, "Heal", object.object, &set);
    let tagged = logger::get_req_info(&ctx).unwrap().get_tags_map();
    assert_eq!(tagged["Heal"], "name=audit-report.csv,pool=2,set=3");

    let options = admin_types::HealOpts {
        dry_run: true,
        ..Default::default()
    };
    let (_, failure) = set.perform_heal_object(&ctx, object, &requested, options).await;
    assert!(failure.is_some());
    let entries = audit.entries.lock().unwrap();
    let [event] = entries.as_slice() else {
        panic!("one heal audit for the requested version")
    };
    assert_eq!(event.event, "HealObject");
    assert_eq!(event.tags["healObject"], "name=audit-report.csv,pool=2,set=3");
    assert_eq!(event.error, "unable to heal 4 missing blocks on drives");
    assert_eq!(event.api.bucket, object.bucket);
    assert_eq!(event.api.objects[0].object_name, object.object);
}
