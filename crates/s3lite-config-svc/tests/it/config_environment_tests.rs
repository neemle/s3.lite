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

#[tokio::test]
async fn dns_webhook_initialization_uses_environment_settings_and_optional_root_cas() {
    let case = std::env::var(CHILD_CASE).ok();
    if let Some(case) = case.as_deref() {
        let state = AppState::new();
        if case == "custom-roots" {
            state.cells.rt.root_c_as.svc_set(Some(Arc::new(Vec::new())));
        }
        let existing = config::dns::new_operator_dns("https://previous.example/buckets", Vec::new()).unwrap();
        *state.cells.cfg.dns_config.write() = Some(existing.clone());
        ConfigApplier::new(&state).lookup_dns_webhook(&Ctx::background()).await;
        let installed = state.cells.cfg.dns_config.read();
        let installed = installed.as_ref().unwrap();
        match case {
            "plain" | "custom-roots" => {
                assert_eq!(installed.string(), "webhookDNS");
                assert!(!Arc::ptr_eq(&existing, installed));
            }
            "bad-env-url" | "empty" => assert!(Arc::ptr_eq(&existing, installed)),
            other => panic!("unexpected DNS test case {other}"),
        }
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
        malformed.entry(subsystem.into()).or_default().entry(config::DEFAULT.into()).or_default().set(config::ENABLE, config::ENABLE_ON);
        applier.apply_logging(&ApplyArgs { ctx: &ctx, server_config: &malformed, drive_counts: vec![], legacy: false }, subsystem).await;
        assert!(registry.get().is_empty());

        let mut targets = config::Config::default();
        if subsystem == config::AUDIT_KAFKA_SUB_SYS {
            for (name, tls) in [("plaintext", config::ENABLE_OFF), ("secured", config::ENABLE_ON)] {
                let mut params = logger::DEFAULT_AUDIT_KAFKA_KVS.clone();
                for (key, value) in [
                    (config::ENABLE, config::ENABLE_ON), ("brokers", "kafka.example:9092"),
                    ("topic", "audit"), ("tls", tls), ("queue_dir", queue_path),
                ] {
                    params.set(key, value);
                }
                targets.entry(subsystem.into()).or_default().insert(name.into(), params);
            }
        } else {
            let mut params = if subsystem == config::AUDIT_WEBHOOK_SUB_SYS {
                logger::DEFAULT_AUDIT_WEBHOOK_KVS.clone()
            } else {
                logger::DEFAULT_LOGGER_WEBHOOK_KVS.clone()
            };
            for (key, value) in [(config::ENABLE, config::ENABLE_ON), ("endpoint", "https://logs.example/events"), ("queue_dir", queue_path)] {
                params.set(key, value);
            }
            targets.entry(subsystem.into()).or_default().insert(config::DEFAULT.into(), params);
        }
        applier.apply_logging(&ApplyArgs { ctx: &ctx, server_config: &targets, drive_counts: vec![], legacy: false }, subsystem).await;
        let installed = registry.get();
        assert_eq!(installed.len(), if subsystem == config::AUDIT_KAFKA_SUB_SYS { 2 } else { 1 });
        assert!(installed.iter().all(|target| !target.is_online(&ctx)));

        applier.apply_logging(&ApplyArgs { ctx: &ctx, server_config: &config::Config::default(), drive_counts: vec![], legacy: false }, subsystem).await;
        assert!(registry.get().is_empty());
    }
    assert_eq!(std::fs::read(&queue_file).unwrap(), b"already occupied");
}
