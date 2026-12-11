//! `ConfigApplier` on a server in its own process: the first load of the configuration (DNS webhook, etcd, site name,
//! notification targets) and the logging sub-systems that have an enabled target. The tests share the process environment
//! and the logger, so they run one at a time.
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_services::internal::config;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::services_server::TestServer;

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const DNS_ENV: &str = "S3LITE_DNS_WEBHOOK_ENDPOINT";

fn parsed(lines: &[&str]) -> config::Config {
    init_help(AppState::new().host_ports());
    let defaults = config::DEFAULT_KVS.read().clone();
    let mut test_config = config::new();
    for line in lines {
        test_config.set_kvs(line, &defaults).unwrap_or_else(|error| panic!("SetKVS({line}): {error}"));
    }
    test_config
}

fn apply<'a>(ctx: &'a Ctx, server_config: &'a config::Config) -> ApplyArgs<'a> {
    ApplyArgs { ctx, server_config, drive_counts: vec![4], legacy: false }
}

/// The server loads the stored configuration `lines` describe, as at boot.
async fn reload_with(server: &TestServer, lines: &[&str]) -> anyhow::Result<()> {
    let objects = server.objects();
    save_server_config_with(&AuthCtx::of(&server.app), &Ctx::background(), &*objects, &parsed(lines)).await?;
    new_config_sys_with(server.app).initialize(&*objects).await
}

fn set_env(value: Option<&str>) {
    match value {
        Some(value) => s3lite_kernel::pkg::envname::override_var(DNS_ENV, Some(value)),
        None => s3lite_kernel::pkg::envname::drop_override(DNS_ENV),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_dns_webhook_of_the_environment_becomes_the_dns_store_when_it_works() {
    let _serial = SERIAL.lock().await;
    let server = TestServer::start("cfg-gaps-dns").await;
    set_env(Some("http://127.0.0.1:1/dns"));
    reload_with(&server, &[]).await.expect("reload");
    assert!(server.app.cells.cfg.dns_config.read().is_some(), "the webhook is the DNS store");
    *server.app.cells.cfg.dns_config.write() = None;

    *server.app.cells.rt.root_c_as.write() = Some(std::sync::Arc::new(vec![vec![1u8, 2, 3]]));
    reload_with(&server, &[]).await.expect("reload with root certificates");
    *server.app.cells.cfg.dns_config.write() = None;
    *server.app.cells.rt.root_c_as.write() = None;

    set_env(Some("env://127.0.0.1:1/dns"));
    reload_with(&server, &[]).await.expect("a webhook that cannot be reached is only logged");
    assert!(server.app.cells.cfg.dns_config.read().is_none());
    set_env(None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_etcd_nobody_answers_for_leaves_the_server_without_etcd() {
    let _serial = SERIAL.lock().await;
    let server = TestServer::start("cfg-gaps-etcd").await;
    reload_with(&server, &["etcd endpoints=http://127.0.0.1:1"]).await.expect("reload");
    assert!(server.app.cells.cfg.etcd_client.read().is_none());
    reload_with(&server, &["etcd endpoints=ftp://nowhere"]).await.expect("an etcd config that does not parse is only logged");
    assert!(server.app.cells.cfg.etcd_client.read().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_name_and_a_notification_target_that_do_not_work_are_logged_not_fatal() {
    let _serial = SERIAL.lock().await;
    let server = TestServer::start("cfg-gaps-site").await;
    reload_with(&server, &["site name=Bad_Name!"]).await.expect("reload");
    reload_with(&server, &["notify_webhook:one enable=on endpoint=http://%zz"]).await.expect("reload");
    assert!(server.app.notify.notify_target_list.read().is_none(), "the target list is dropped when a target fails");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_config_that_does_not_parse_is_logged() {
    let _serial = SERIAL.lock().await;
    let (state, ctx) = (AppState::new(), Ctx::background());
    let applier = ConfigApplier::new(&state);
    applier.set_server_config(config::new());
    let broken = parsed(&["drive max_timeout=never"]);
    applier.apply_with(&apply(&ctx, &broken), config::DRIVE_SUB_SYS).await.expect("only logged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_webhook_targets_of_the_logger_and_the_audit_get_their_transport_and_agent() {
    let _serial = SERIAL.lock().await;
    let sink = HttpServer::start(|_, _| Resp::empty(200));
    let endpoint = format!("endpoint={}/sink", sink.base());
    let (state, ctx) = (AppState::new(), Ctx::background());
    let logger_line = format!("logger_webhook:gaps enable=on {endpoint}");
    let audit_line = format!("audit_webhook:gaps enable=on {endpoint}");
    let enabled = parsed(&[&logger_line, &audit_line]);
    let applier = ConfigApplier::new(&state);
    applier.apply_with(&apply(&ctx, &enabled), config::LOGGER_WEBHOOK_SUB_SYS).await.expect("logger webhook");
    applier.apply_with(&apply(&ctx, &enabled), config::AUDIT_WEBHOOK_SUB_SYS).await.expect("audit webhook");

    let dead = parsed(&["logger_webhook:gaps enable=on endpoint=http://127.0.0.1:1/sink", "audit_webhook:gaps enable=on endpoint=http://127.0.0.1:1/sink"]);
    applier.apply_with(&apply(&ctx, &dead), config::LOGGER_WEBHOOK_SUB_SYS).await.expect("an unreachable target is only logged");
    applier.apply_with(&apply(&ctx, &dead), config::AUDIT_WEBHOOK_SUB_SYS).await.expect("an unreachable target is only logged");

    let off = parsed(&["logger_webhook:gaps enable=off", "audit_webhook:gaps enable=off"]);
    applier.apply_with(&apply(&ctx, &off), config::LOGGER_WEBHOOK_SUB_SYS).await.expect("switched off");
    applier.apply_with(&apply(&ctx, &off), config::AUDIT_WEBHOOK_SUB_SYS).await.expect("switched off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_audit_kafka_config_that_does_not_parse_or_cannot_connect_is_logged() {
    let _serial = SERIAL.lock().await;
    let (state, ctx) = (AppState::new(), Ctx::background());
    let applier = ConfigApplier::new(&state);
    let broken = parsed(&["audit_kafka:gaps enable=on brokers=127.0.0.1:1 topic=audit queue_size=-1"]);
    applier.apply_with(&apply(&ctx, &broken), config::AUDIT_KAFKA_SUB_SYS).await.expect("only logged");
    let tls = parsed(&["audit_kafka:gaps enable=on brokers=127.0.0.1:1 topic=audit tls=on"]);
    applier.apply_with(&apply(&ctx, &tls), config::AUDIT_KAFKA_SUB_SYS).await.expect("only logged");
    let off = parsed(&["audit_kafka:gaps enable=off"]);
    applier.apply_with(&apply(&ctx, &off), config::AUDIT_KAFKA_SUB_SYS).await.expect("switched off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_encryption_without_a_kms_ends_the_process() {
    let _serial = SERIAL.lock().await;
    let server = TestServer::start("cfg-gaps-auto-encryption").await;
    let exits = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorder = exits.clone();
    let previous = s3lite_services::internal::logger::EXIT_FUNC.read().clone();
    *s3lite_services::internal::logger::EXIT_FUNC.write() = std::sync::Arc::new(move |code| recorder.lock().unwrap().push(code));
    let name = "S3LITE_KMS_AUTO_ENCRYPTION";
    s3lite_kernel::pkg::envname::override_var(name, Some("on"));
    reload_with(&server, &[]).await.expect("reload");
    s3lite_kernel::pkg::envname::drop_override(name);
    *s3lite_services::internal::logger::EXIT_FUNC.write() = previous;
    assert_eq!(*exits.lock().unwrap(), [1], "the node cannot encrypt everything without a KMS");
}
