use s3lite_config_svc::cmd::AppState;
use s3lite_config_svc::internal::{config, logger};
use s3lite_config_svc::{ApplyArgs, ConfigApplier};
use s3lite_crypto::internal::crypto::ENV_KMS_AUTO_ENCRYPTION;
use s3lite_ctx::Ctx;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

pub(super) const CHILD_CASE: &str = "S3LITE_CONFIG_UNIT_TEST_CHILD";

pub(super) fn isolated_test(test: &str, case: &str) -> Command {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", test, "--nocapture"]).env(CHILD_CASE, case);
    child
}

pub(super) fn assert_child_passed(child: &mut Command) {
    let output = child.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("1 passed"), "the isolated test must run: {stdout}");
}


/// The child: looks up the DNS webhook of its environment over a store that was configured before.
async fn look_up_dns_webhook(case: &str) {
    let state = AppState::new();
    if case == "custom-roots" {
        state.cells.rt.root_c_as.svc_set(Some(Arc::new(Vec::new())));
    }
    let existing = config::dns::new_operator_dns("https://previous.example/buckets", Vec::new()).unwrap();
    *state.cells.cfg.dns_config.write() = Some(existing.clone());
    ConfigApplier::new(&state).lookup_dns_webhook(&Ctx::background()).await;
    let installed = state.cells.cfg.dns_config.read();
    let installed = installed.as_ref().unwrap();
    let replaced = ["plain", "custom-roots"].contains(&case);
    assert!(replaced || ["bad-env-url", "empty"].contains(&case), "unexpected DNS test case {case}");
    assert_eq!(!Arc::ptr_eq(&existing, installed), replaced);
    if replaced {
        assert_eq!(installed.string(), "webhookDNS");
    }
}

#[tokio::test]
async fn dns_webhook_initialization_uses_environment_settings_and_optional_root_cas() {
    if let Ok(case) = std::env::var(CHILD_CASE) {
        look_up_dns_webhook(&case).await;
        return;
    }

    let test = "config_environment_tests::dns_webhook_initialization_uses_environment_settings_and_optional_root_cas";
    for (case, value) in [
        ("plain", "https://dns.example/buckets"),
        ("custom-roots", "https://dns.example/buckets"),
        ("bad-env-url", "env://["),
        ("empty", ""),
    ] {
        let mut child = isolated_test(test, case);
        child.env(config::ENV_DNS_WEBHOOK, value).env_remove(format!("_{}", config::ENV_DNS_WEBHOOK));
        assert_child_passed(&mut child);
    }
}

#[test]
fn enabling_auto_encryption_without_a_kms_requests_a_fatal_exit() {
    if std::env::var_os(CHILD_CASE).is_some() {
        let state = AppState::new();
        let exit_status = Arc::new(AtomicI32::new(0));
        let code = exit_status.clone();
        *logger::EXIT_FUNC.write() = Arc::new(move |status| code.store(status, Ordering::SeqCst));
        ConfigApplier::new(&state).lookup_site_and_crypto(&Ctx::background(), &config::Config::default());
        assert!(state.cells.cfg.auto_encryption.load(Ordering::SeqCst));
        assert_eq!(exit_status.load(Ordering::SeqCst), 1);
        return;
    }

    let test = "config_environment_tests::enabling_auto_encryption_without_a_kms_requests_a_fatal_exit";
    let mut child = isolated_test(test, "missing-kms");
    child.env(ENV_KMS_AUTO_ENCRYPTION, config::ENABLE_ON);
    assert_child_passed(&mut child);
}


fn kafka_target(tls: &str, queue_path: &str) -> config::KVS {
    let mut params = logger::DEFAULT_AUDIT_KAFKA_KVS.clone();
    let brokers = ("brokers", "kafka.example:9092");
    let settings = [(config::ENABLE, config::ENABLE_ON), brokers, ("topic", "audit"), ("tls", tls), ("queue_dir", queue_path)];
    for (key, value) in settings {
        params.set(key, value);
    }
    params
}

fn webhook_target(subsystem: &str, queue_path: &str) -> config::KVS {
    let mut params = if subsystem == config::AUDIT_WEBHOOK_SUB_SYS {
        logger::DEFAULT_AUDIT_WEBHOOK_KVS.clone()
    } else {
        logger::DEFAULT_LOGGER_WEBHOOK_KVS.clone()
    };
    let endpoint = ("endpoint", "https://logs.example/events");
    for (key, value) in [(config::ENABLE, config::ENABLE_ON), endpoint, ("queue_dir", queue_path)] {
        params.set(key, value);
    }
    params
}

/// The targets of a sub-system, every one of which keeps its queue in `queue_path`.
fn queued_targets(subsystem: &str, queue_path: &str) -> config::Config {
    let named = if subsystem == config::AUDIT_KAFKA_SUB_SYS {
        vec![
            ("plaintext", kafka_target(config::ENABLE_OFF, queue_path)),
            ("secured", kafka_target(config::ENABLE_ON, queue_path)),
        ]
    } else {
        vec![(config::DEFAULT, webhook_target(subsystem, queue_path))]
    };
    let mut targets = config::Config::default();
    for (name, params) in named {
        targets.entry(subsystem.into()).or_default().insert(name.into(), params);
    }
    targets
}

async fn reload_logging(applier: &ConfigApplier<'_>, ctx: &Ctx, server_config: &config::Config, subsystem: &str) {
    let args = ApplyArgs { ctx, server_config, drive_counts: vec![], legacy: false };
    applier.apply_logging(&args, subsystem).await;
}

#[tokio::test]
async fn logging_reload_reports_unusable_settings_and_targets_whose_queue_path_is_a_file() {
    if std::env::var_os(CHILD_CASE).is_none() {
        let test = "config_environment_tests::logging_reload_reports_unusable_settings_and_targets_whose_queue_path_is_a_file";
        assert_child_passed(&mut isolated_test(test, "log-reload"));
        return;
    }

    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let ctx = Ctx::background();
    let directory = crate::config_migration_tests::ConfigDirectory::new(&state);
    let queue_file = directory.0.join("log-queue");
    std::fs::write(&queue_file, b"already occupied").unwrap();
    let queue_path = queue_file.to_str().unwrap();
    for (subsystem, registry) in [
        (config::LOGGER_WEBHOOK_SUB_SYS, &*logger::SYSTEM_TARGETS),
        (config::AUDIT_WEBHOOK_SUB_SYS, &*logger::AUDIT_TARGETS),
        (config::AUDIT_KAFKA_SUB_SYS, &*logger::AUDIT_TARGETS),
    ] {
        let mut malformed = config::Config::default();
        let target = malformed.entry(subsystem.into()).or_default().entry(config::DEFAULT.into()).or_default();
        target.set(config::ENABLE, config::ENABLE_ON);
        reload_logging(&applier, &ctx, &malformed, subsystem).await;
        assert!(registry.get().is_empty());

        reload_logging(&applier, &ctx, &queued_targets(subsystem, queue_path), subsystem).await;
        let installed = registry.get();
        assert_eq!(installed.len(), if subsystem == config::AUDIT_KAFKA_SUB_SYS { 2 } else { 1 });
        assert!(installed.iter().all(|target| !target.is_online(&ctx)));

        reload_logging(&applier, &ctx, &config::Config::default(), subsystem).await;
        assert!(registry.get().is_empty());
    }
    assert_eq!(std::fs::read(&queue_file).unwrap(), b"already occupied");
}
