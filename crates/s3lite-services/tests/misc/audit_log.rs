//! The audit log entry points of the services: what an audit target receives for a finished call, and the hooks the logger
//! reads the deployment ID and the version from.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::logger::audit::Entry;
use anyhow::anyhow;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::deliver_entry;
use s3lite_service_core::cmd::{AppState, BucketMetadataRegistry, BucketMetadataStore, VERSION};
use s3lite_service_core::cmd::auth_types::ReqHead;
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
use s3lite_services::internal::logger::{self, LogSink, ResponseInfo, AUDIT_TARGETS};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A log target that keeps the entries of one kind it is given.
struct Capture<Kept> {
    entries: Mutex<Vec<Kept>>,
}

impl<Kept> Default for Capture<Kept> {
    fn default() -> Self {
        Capture { entries: Mutex::new(Vec::new()) }
    }
}

#[async_trait]
impl<Kept: Clone + Send + Sync + 'static> LogSink for Capture<Kept> {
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
        if let Some(entry) = entry.downcast_ref::<Kept>() {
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

/// The audit targets are process wide: the tests that register one run one after the other.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn captured_by<Run: FnOnce()>(run: Run) -> Vec<Entry> {
    let _serial = SERIAL.lock().await;
    let capture = Arc::new(Capture::<Entry>::default());
    AUDIT_TARGETS.set(vec![capture.clone()]);
    run();
    AUDIT_TARGETS.set(Vec::new());
    let entries = capture.entries.lock().unwrap().clone();
    entries
}

fn marked(trigger: &str) -> Ctx {
    let entry = Entry { trigger: trigger.to_string(), event: "marker".to_string(), ..Default::default() };
    logger::set_audit_entry(&Ctx::background(), Arc::new(entry))
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_audit_target_nothing_is_built_or_sent() {
    let _serial = SERIAL.lock().await;
    AUDIT_TARGETS.set(Vec::new());
    logger::audit_log(&marked("nowhere"));
    logger::audit_log_with(&marked("nowhere"), None, (HashMap::new(), &[]), None);
    let head = ReqHead::new(&::http::Method::GET, &"/bucket/key".parse().unwrap(), &::http::HeaderMap::new(), "10.1.2.3:4000", false);
    logger::audit_log_with(&Ctx::background(), Some((&head, &::http::HeaderMap::new())), (HashMap::new(), &[]), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_without_a_request_sends_the_entry_of_its_context() {
    let ctx = marked("task-entry");
    let entries = captured_by(|| logger::audit_log(&ctx)).await;
    assert_eq!(entries.iter().filter(|entry| entry.trigger == "task-entry").count(), 1);
    let with = captured_by(|| logger::audit_log_with(&ctx, None, (HashMap::new(), &[]), None)).await;
    assert_eq!(with.iter().filter(|entry| entry.trigger == "task-entry").count(), 1);
}

fn finished_call(path: &str) -> (ReqHead, ::http::HeaderMap) {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "s3.example.com".parse().unwrap());
    headers.insert(::http::header::USER_AGENT, "audit-test-agent".parse().unwrap());
    headers.insert(::http::header::CONTENT_LENGTH, "512".parse().unwrap());
    let head = ReqHead::new(&::http::Method::PUT, &path.parse().unwrap(), &headers, "10.1.2.3:4000", false);
    let mut response_headers = ::http::HeaderMap::new();
    response_headers.insert("x-amz-request-id", "REQ-1".parse().unwrap());
    (head, response_headers)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_call_is_audited_with_its_request_claims_and_reply() {
    let (head, response_headers) = finished_call("/audit-bucket/audit-key");
    let claims = HashMap::from([("sub".to_string(), serde_json::json!("alice")), ("token".to_string(), serde_json::json!("secret-token"))]);
    let reply = ResponseInfo { status_code: 200, output_bytes: 2048, header_bytes: 120, start_time: s3lite_time::Timestamp::now(), ttfb: Duration::from_millis(5) };
    let entries = captured_by(|| logger::audit_log_with(&Ctx::background(), Some((&head, &response_headers)), (claims, &["token"]), Some(reply))).await;
    let entry = entries.iter().find(|entry| entry.req_path == "/audit-bucket/audit-key").expect("the call was audited");
    assert_eq!((entry.trigger.as_str(), entry.remote_host.as_str()), ("incoming", "10.1.2.3"));
    assert_eq!(entry.req_claims.get("sub"), Some(&serde_json::json!("alice")));
    assert!(!entry.req_claims.contains_key("token"), "a filtered key is left out");
    assert_eq!((entry.api.input_bytes, entry.api.output_bytes, entry.api.status_code, entry.api.status.as_str()), (512, 2048, 200, "OK"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_without_reply_statistics_reports_unknown_output() {
    let (head, response_headers) = finished_call("/audit-bucket/no-reply");
    let entries = captured_by(|| logger::audit_log_with(&Ctx::background(), Some((&head, &response_headers)), (HashMap::new(), &[]), None)).await;
    let entry = entries.iter().find(|entry| entry.req_path == "/audit-bucket/no-reply").expect("audited");
    assert_eq!((entry.api.output_bytes, entry.api.status_code), (-1, 0));
}

#[test]
fn the_logger_reads_the_deployment_id_and_the_version_of_the_node() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("deployment-7".to_string())));
    logger::install_hooks(app.host_ports());
    assert_eq!(logger::deployment_id(), "deployment-7");
    assert_eq!(logger::server_version(), VERSION);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hook_of_the_storage_class_configuration_is_installed_once() {
    let _serial = SERIAL.lock().await;
    s3lite_services::internal::config::install_hooks();
    assert!(!s3lite_services::internal::config::storageclass::set_log_once_hook(|_, _| {}), "the hook of the node is installed: the first call won");
    s3lite_services::internal::config::storageclass::config_log_once_if(anyhow::anyhow!("storage class hook error"), "hook-test-id");
}
