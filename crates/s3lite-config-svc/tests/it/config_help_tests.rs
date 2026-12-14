//! The help of every sub-system, and the settings that the applier reads for itself.
use s3lite_config_svc::cmd::{AppState, ConfigApplier};
use s3lite_config_svc::internal::config;
use s3lite_config_svc::{get_help, init_help};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[test]
fn every_listed_sub_system_describes_its_keys_by_name_and_by_environment_variable() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    state.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    init_help(state.host_ports());

    let listed = get_help("", "", false).unwrap().keys_help;
    assert!(listed.0.iter().any(|entry| entry.key == config::NOTIFY_WEBHOOK_SUB_SYS));
    let mut multiple = 0;
    for entry in &listed.0 {
        let plain = get_help(&entry.key, "", false).unwrap();
        let env = get_help(&entry.key, "", true).unwrap();
        assert_eq!(plain.sub_sys, entry.key);
        assert_eq!(plain.keys_help.0.len(), env.keys_help.0.len(), "{}", entry.key);
        for key in &env.keys_help.0 {
            assert!(key.key.starts_with(config::ENV_PREFIX), "{}: {}", entry.key, key.key);
        }
        multiple += usize::from(plain.multiple_targets);
    }
    assert!(multiple > 0, "targets can be configured more than once");
}

#[tokio::test]
async fn enabled_etcd_settings_are_returned_and_invalid_ones_leave_etcd_off() {
    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let ctx = Ctx::background();

    let mut settings = config::Config::default();
    let target = settings.entry(config::ETCD_SUB_SYS.into()).or_default().entry(config::DEFAULT.into()).or_default();
    target.set("endpoints", "http://127.0.0.1:1");
    target.set("path_prefix", "/tenant/");
    let used = applier.lookup_etcd(&ctx, &settings).await;
    assert!(used.enabled);
    assert_eq!(used.path_prefix, "/tenant/");

    let bad = crate::config_reload_fixture::settings_with(config::ETCD_SUB_SYS, "unknown_setting", "value");
    assert!(!applier.lookup_etcd(&ctx, &bad).await.enabled);
}

#[tokio::test]
async fn notification_targets_are_loaded_with_the_trust_roots_of_the_node() {
    let state = AppState::new();
    *state.cells.rt.root_c_as.write() = Some(Arc::new(Vec::new()));
    let applier = ConfigApplier::new(&state);

    applier.lookup_targets(&Ctx::background(), &config::Config::default()).await;
    assert!(state.notify.notify_target_list.read().is_some());
}
