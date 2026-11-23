use crate::cmd::*;
use crate::internal::logger::target::loggertypes as types;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_urlkit as url;
use crate::cmd::tests::admin_support::mark_healing;
use crate::cmd::tests::server::TestServer;
use crate::admin_types;
use crate::internal::event::{EventTarget, TargetID};
use crate::internal::{kms, logger};
use crate::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::standard_directory;
use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::cmd::tests::info_edges::health_are::reports;
use crate::cmd::tests::info_edges::down_kms::DownKms;

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_does_not_say_its_status_is_left_out_of_the_info() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(fetch_kms_status(state.host_ports(), &Ctx::background()).await.is_empty(), "no KMS");
    let server = TestServer::start("info-kms-down").await;
    let mut broken = kms::new_builtin("alpha", &[7u8; 32]).expect("the built-in KMS");
    broken.conn = Box::new(DownKms);
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*broken));
    assert!(fetch_kms_status(server.app.host_ports(), &Ctx::background()).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_an_object_layer_is_initializing_and_one_with_a_broken_storage_reports_the_errors() {
    use super::super::faulty_objects::FaultyObjects;
    let server = TestServer::start("info-states").await;
    let objects = FaultyObjects::install(server.app);
    objects.fail("get_object_n_info");
    let info = server.get("/api/v1/info").await.json();
    assert!(info["buckets"]["error"].as_str().is_some_and(|error| !error.is_empty()), "{info}");
    let written = reports(&server, "minioconfig=true", None).await;
    assert!(written.last().is_some_and(|report| !report.srv.config.error.is_empty()), "the configuration that cannot be read is reported");
    *server.app.infra.objects.write() = None;
    let initializing = server.get("/api/v1/info").await.json();
    assert_eq!(initializing["mode"], "initializing", "{initializing}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_health_report_waits_for_its_lock_and_the_usage_needs_the_storage() {
    use super::super::faulty_objects::FaultyObjects;
    let server = TestServer::start("info-lock").await;
    let objects = server.objects();
    let lock = objects.new_ns_lock(objects.sys_dirs().meta(), &["health-check-in-progress"]);
    let held = lock.get_lock(&Ctx::background(), &server.app.infra.operation_timeout).await.expect("the lock is free");
    let waiting = server.get("/api/v1/health-info?deadline=1s").await;
    lock.unlock_exclusive(held);
    assert_eq!(waiting.status / 100, 5, "{}", waiting.text());
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_object_n_info");
    faulty.fail("get_object_info");
    let usage = server.get("/api/v1/usage").await;
    assert_eq!(usage.status / 100, 5, "{}", usage.text());
}
