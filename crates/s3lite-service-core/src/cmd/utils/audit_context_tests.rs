use super::*;
use crate::admin_types::logger::audit as xaudit;
use crate::cmd::AppState;
use crate::internal::logger;
use crate::prelude::{Arc, HashMap, Result};
use logger::target::loggertypes;
use s3lite_ctx::Ctx;
use std::any::Any;

static AUDIT_TESTS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

struct AuditEntries {
    bucket: &'static str,
    entries: parking_lot::Mutex<Vec<xaudit::Entry>>,
}

impl AuditEntries {
    fn for_bucket(bucket: &'static str) -> (Arc<Self>, RegisteredAuditSink) {
        let sink = Arc::new(Self {
            bucket,
            entries: parking_lot::Mutex::new(Vec::new()),
        });
        let registered = RegisteredAuditSink(sink.clone());
        assert!(logger::AUDIT_TARGETS.add_if_absent(registered.0.clone()));
        (sink, registered)
    }
}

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
            && entry.api.bucket == self.bucket
        {
            self.entries.lock().push(entry.clone());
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
    let _audit = AUDIT_TESTS.lock();
    let app = AppState::new();
    let (sink, _registered) = AuditEntries::for_bucket("records-audit-context-test");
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

    let entries = sink.entries.lock();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].tags.get("pool-id"), Some(&serde_json::json!("pool-source")));
    assert_eq!(
        entries[0].tags.get("destination-pool"),
        Some(&serde_json::json!("pool-target"))
    );
    assert_eq!(entries[0].api.objects[0].object_name, "report.json");
    assert_eq!(entries[0].api.objects[0].version_id, "release");
}

#[test]
fn audit_adapters_report_an_incoming_exchange_and_a_background_entry() {
    use crate::cmd::ReqHead;
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let _audit = AUDIT_TESTS.lock();
    let (sink, _registered) = AuditEntries::for_bucket("records-audit-exchange-test");
    let request = logger::ReqInfo {
        api: "GetObject".into(),
        bucket_name: sink.bucket.to_owned().into(),
        object_name: "monthly.json".to_owned().into(),
        ..Default::default()
    };
    let ctx = logger::set_req_info(&Ctx::background(), Arc::new(request));
    let head = ReqHead::new(
        &::http::Method::GET,
        &"https://storage.example.test/records-audit-exchange-test/monthly.json?versionId=archive"
            .parse()
            .unwrap(),
        &::http::HeaderMap::new(),
        "192.0.2.52:9000",
        true,
    );
    let response_headers = ::http::HeaderMap::new();
    logger::audit_log_with(
        &ctx,
        Some((&head, &response_headers)),
        (
            HashMap::from([
                ("user".into(), serde_json::json!("reader")),
                ("internal".into(), serde_json::json!("excluded")),
            ]),
            &["internal"],
        ),
        Some(logger::ResponseInfo {
            status_code: 206,
            output_bytes: 231,
            header_bytes: 44,
            start_time: Timestamp::now(),
            ttfb: Duration::from_millis(1),
        }),
    );
    let mut background = xaudit::Entry {
        event: "lifecycle-expiry".into(),
        ..Default::default()
    };
    background.api.bucket = sink.bucket.into();
    let ctx = logger::set_audit_entry(&ctx, Arc::new(background));
    logger::audit_log_with(&ctx, None, (HashMap::new(), &[]), None);

    let entries = sink.entries.lock();
    assert_eq!(entries.len(), 2);
    let incoming = &entries[0];
    assert_eq!(incoming.trigger, "incoming");
    assert_eq!(incoming.api.name, "GetObject");
    assert_eq!(incoming.api.object, "monthly.json");
    assert_eq!(incoming.req_host, "storage.example.test");
    assert_eq!(incoming.remote_host, "192.0.2.52");
    assert_eq!(incoming.req_query["versionId"], "archive");
    assert_eq!(incoming.req_claims["user"], "reader");
    assert!(!incoming.req_claims.contains_key("internal"));
    assert_eq!((incoming.api.status_code, incoming.api.output_bytes), (206, 231));
    assert_eq!(entries[1].event, "lifecycle-expiry");
}

#[test]
fn audit_logging_is_available_without_any_sinks_and_uses_live_deployment_facts_after_bootstrap() {
    use s3lite_ports::hubs::node::DeploymentRecorder;

    let _audit = AUDIT_TESTS.lock();
    let ctx = Ctx::background();
    assert!(logger::audit_targets().is_empty());
    logger::audit_log(&ctx);
    logger::audit_log_with(&ctx, None, (HashMap::new(), &[]), None);

    let app = AppState::new();
    let core = s3lite_logger::internal::logger::HttpHooks {
        deployment_id: Arc::new(String::new),
        server_version: Arc::new(String::new),
    };
    let _restore = scopeguard::guard(core, s3lite_logger::internal::logger::set_http_hooks);
    logger::install_hooks(app.host_ports());
    assert_eq!(s3lite_logger::internal::logger::server_version(), crate::cmd::VERSION);
    assert!(s3lite_logger::internal::logger::deployment_id().is_empty());
    app.cells.rt.record_deployment_id("test-deployment");
    assert_eq!(s3lite_logger::internal::logger::deployment_id(), "test-deployment");
}
