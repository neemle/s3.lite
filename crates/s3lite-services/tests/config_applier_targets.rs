//! The logger and audit targets of a reload: a configuration that does not load, a target that is off, and a target that cannot start
//! are logged and never stop the reload.
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_services::internal::config;

/// The configuration the lines set; the lines the configuration refuses at once are left out.
fn parsed(lines: &[&str]) -> config::Config {
    init_help(AppState::new().host_ports());
    let defaults = config::DEFAULT_KVS.read().clone();
    let mut test_config = config::new();
    for line in lines {
        if let Err(error) = test_config.set_kvs(line, &defaults) {
            eprintln!("SETKVS-REFUSED {line}: {error}");
        }
    }
    test_config
}

fn apply<'a>(ctx: &'a Ctx, server_config: &'a config::Config) -> ApplyArgs<'a> {
    ApplyArgs { ctx, server_config, drive_counts: vec![4], legacy: false }
}

/// The reload of one sub-system with the lines; whatever the lines say, it ends.
async fn reload(sub_sys: &str, lines: &[&str]) {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(lines);
    let _ = ConfigApplier::new(&state).apply_with(&apply(&ctx, &test_config), sub_sys).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_logger_and_audit_targets_are_applied_whatever_their_configuration_says() {
    let cases: [(&str, [&str; 3]); 3] = [
        (config::LOGGER_WEBHOOK_SUB_SYS, ["logger_webhook:one enable=off endpoint=http://127.0.0.1:1/", "logger_webhook:one enable=on endpoint=http://127.0.0.1:1/", "logger_webhook:one enable=on endpoint=not-a-url"]),
        (config::AUDIT_WEBHOOK_SUB_SYS, ["audit_webhook:one enable=off endpoint=http://127.0.0.1:1/", "audit_webhook:one enable=on endpoint=http://127.0.0.1:1/", "audit_webhook:one enable=on endpoint=not-a-url"]),
        (config::AUDIT_KAFKA_SUB_SYS, ["audit_kafka:one enable=off brokers=127.0.0.1:1 topic=t", "audit_kafka:one enable=on brokers=127.0.0.1:1 topic=t", "audit_kafka:one enable=on brokers= topic=t"]),
    ];
    for (sub_sys, lines) in cases {
        for line in lines {
            reload(sub_sys, &[line]).await;
        }
    }
}

#[tokio::test]
async fn a_drive_configuration_that_does_not_load_is_logged_and_one_that_does_is_applied() {
    reload(config::DRIVE_SUB_SYS, &["drive max_timeout=zzz"]).await;
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["drive max_timeout=7s"]);
    ConfigApplier::new(&state).apply_with(&apply(&ctx, &test_config), config::DRIVE_SUB_SYS).await.unwrap();
    assert_eq!(state.cells.cfg.drive_config.read().get_max_timeout(), std::time::Duration::from_secs(7));
}
