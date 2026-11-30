use super::*;
use crate::admin_types::logger::audit as xaudit;
use crate::cmd::AppState;
use crate::internal::logger;
use crate::prelude::{Arc, HashMap, Result};
use logger::target::loggertypes;
use s3lite_ctx::Ctx;
use std::any::Any;

#[derive(Default)]
struct AuditEntries(parking_lot::Mutex<Vec<xaudit::Entry>>);

#[async_trait::async_trait]
impl logger::LogSink for AuditEntries {
    fn string(&self) -> String {
        "decommission audit capture".into()
    }

    fn endpoint(&self) -> String {
        String::new()
    }

    fn stats(&self) -> loggertypes::TargetStats {
        loggertypes::TargetStats::default()
    }

    async fn initialize(&self, _: &Ctx) -> Result<()> {
        Ok(())
    }

    fn is_online(&self, _: &Ctx) -> bool {
        true
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _: &Ctx, entry: &dyn Any) -> Result<()> {
        if let Some(entry) = entry.downcast_ref::<xaudit::Entry>()
            && entry.event == "decommission"
            && entry.api.bucket == "records-audit-context-test"
        {
            self.0.lock().push(entry.clone());
        }
        Ok(())
    }

    fn type_(&self) -> loggertypes::TargetType {
        loggertypes::TARGET_HTTP
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct RegisteredAuditSink(Arc<dyn logger::LogSink>);

impl Drop for RegisteredAuditSink {
    fn drop(&mut self) {
        logger::AUDIT_TARGETS
            .mu
            .write()
            .retain(|target| !Arc::ptr_eq(target, &self.0));
    }
}

#[test]
fn decommission_audit_records_include_tags_from_the_request_context() {
    let app = AppState::new();
    let sink = Arc::new(AuditEntries::default());
    let registered = RegisteredAuditSink(sink.clone());
    assert!(logger::AUDIT_TARGETS.add_if_absent(registered.0.clone()));
    let request = Arc::new(logger::ReqInfo::default());
    request.append_tags("pool-id", "pool-source");
    let ctx = logger::set_req_info(&Ctx::background(), request);
    let options = AuditLogOptions {
        event: "decommission".into(),
        api_name: "MoveObject".into(),
        bucket: "records-audit-context-test".into(),
        object: "report.json".into(),
        version_id: "release".into(),
        tags: HashMap::from([("destination-pool".into(), "pool-target".into())]),
        ..Default::default()
    };

    audit_log_internal(app.host_ports(), &ctx, options);

    let entries = sink.0.lock();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].tags.get("pool-id"), Some(&serde_json::json!("pool-source")));
    assert_eq!(
        entries[0].tags.get("destination-pool"),
        Some(&serde_json::json!("pool-target"))
    );
    assert_eq!(entries[0].api.objects[0].object_name, "report.json");
    assert_eq!(entries[0].api.objects[0].version_id, "release");
}
