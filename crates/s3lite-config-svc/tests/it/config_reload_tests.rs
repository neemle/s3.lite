//! Applying and reloading the server configuration: worker limits, DNS store, targets and help.
use s3lite_config_svc::cmd::{AppState, ConfigApplier, ExpiryStateHandle};
use s3lite_config_svc::internal::config::{self, dns};
use s3lite_ctx::Ctx;
use s3lite_etcd::internal::config::etcd;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::config_storage_fixture_tests::ConfigObjects;

use crate::config_reload_fixture::{settings_with, WorkerCount, PresentDnsStore, state_with_domains, with_etcd};

#[tokio::test]
async fn invalid_reload_settings_abort_compression_and_report_but_store_worker_settings() {
    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let objects = ConfigObjects::default();
    let ctx = Ctx::background();
    applier.set_server_config(config::Config::default());

    let corrupt = settings_with(config::COMPRESSION_SUB_SYS, "unknown_setting", "value");
    let error = applier.apply_dynamic_config(&ctx, &objects, &corrupt).await.unwrap_err();
    assert!(error.to_string().contains("Unable to setup Compression"), "{error:#}");
    assert!(state.cells.cfg.server_config.read().as_ref().unwrap().get(config::COMPRESSION_SUB_SYS).is_none());
    applier.lookup_configs(&mut corrupt.clone(), &objects).await;

    for (subsystem, group) in [
        (config::HEAL_SUB_SYS, "heal"),
        (config::BATCH_SUB_SYS, "batch"),
        (config::SCANNER_SUB_SYS, "scanner"),
        (config::ILM_SUB_SYS, "ilm"),
    ] {
        let bad = settings_with(subsystem, "unknown_setting", "value");
        let error = applier.apply_dynamic_config_for_sub_sys(&ctx, &objects, &bad, subsystem).await.unwrap_err();
        assert!(error.to_string().contains(&format!("Unable to apply {group} config")), "{error:#}");
        assert_eq!(state.cells.cfg.server_config.read().as_ref().unwrap().sub(subsystem), bad.sub(subsystem));
    }
}

#[tokio::test]
async fn invalid_api_drive_storage_site_and_target_settings_keep_usable_defaults() {
    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let objects = ConfigObjects::default();
    let ctx = Ctx::background();

    for subsystem in [config::API_SUB_SYS, config::DRIVE_SUB_SYS, config::STORAGE_CLASS_SUB_SYS] {
        let bad = settings_with(subsystem, "unknown_setting", "value");
        applier.apply_dynamic_config_for_sub_sys(&ctx, &objects, &bad, subsystem).await.unwrap();
    }
    assert!(state.repl.remote_instance_transport.read().unwrap().is_some());
    assert_eq!(state.cells.cfg.drive_config.read().get_max_timeout().as_secs(), 30);

    let bad = settings_with(config::SITE_SUB_SYS, "region", "contains spaces");
    applier.lookup_site_and_crypto(&ctx, &bad);
    assert!(state.cells.cfg.site.read().region().is_empty());

    applier.lookup_targets(&ctx, &config::Config::default()).await;
    assert!(state.notify.notify_target_list.read().is_some());
    let bad = settings_with(config::NOTIFY_WEBHOOK_SUB_SYS, config::ENABLE, config::ENABLE_ON);
    applier.lookup_targets(&ctx, &bad).await;
    assert!(state.notify.notify_target_list.read().is_none());
}

#[tokio::test]
async fn an_unhandled_group_can_be_stored_for_its_own_service_to_consume() {
    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let objects = ConfigObjects::default();
    let ctx = Ctx::background();
    applier.set_server_config(config::Config::default());
    let site = settings_with(config::SITE_SUB_SYS, "name", "site-one");
    applier.apply_dynamic_config_for_sub_sys(&ctx, &objects, &site, config::SITE_SUB_SYS).await.unwrap();
    assert_eq!(state.cells.cfg.server_config.read().as_ref().unwrap().sub(config::SITE_SUB_SYS), site.sub(config::SITE_SUB_SYS));
    assert!(state.cells.cfg.site.read().name().is_empty());
}

#[tokio::test]
async fn a_lifecycle_reload_applies_each_worker_limit_to_its_own_service() {
    let state = AppState::new();
    let expiry = Arc::new(WorkerCount::default());
    let transition = Arc::new(WorkerCount::default());
    state.ilm.expiry_state.svc_set(Some(expiry.clone()));
    state.ilm.transition_state.svc_set(Some(transition.clone()));
    let mut settings = settings_with(config::ILM_SUB_SYS, "transition_workers", "8");
    settings.get_mut(config::ILM_SUB_SYS).unwrap().get_mut(config::DEFAULT).unwrap().set("expiration_workers", "12");

    ConfigApplier::new(&state).apply_dynamic_config_for_sub_sys(
        &Ctx::background(), &ConfigObjects::default(), &settings, config::ILM_SUB_SYS,
    ).await.unwrap();

    assert_eq!(expiry.figures().workers, 12);
    assert_eq!(transition.0.load(Ordering::SeqCst), 8);
}

#[tokio::test]
async fn the_core_dns_is_not_looked_up_without_domains_addresses_or_an_etcd_client() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let bare = AppState::new();
    ConfigApplier::new(&bare).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(bare.cells.cfg.dns_config.read().is_none());

    let without_etcd = state_with_domains();
    ConfigApplier::new(&without_etcd).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(without_etcd.cells.cfg.dns_config.read().is_none());

    let without_domains = AppState::new();
    with_etcd(&without_domains);
    ConfigApplier::new(&without_domains).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(without_domains.cells.cfg.dns_config.read().is_none());
}

#[tokio::test]
async fn a_dns_store_that_is_there_is_not_replaced_by_the_core_dns() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let state = state_with_domains();
    with_etcd(&state);
    let store: Arc<dyn dns::Store> = Arc::new(PresentDnsStore);
    *state.cells.cfg.dns_config.write() = Some(store.clone());
    ConfigApplier::new(&state).lookup_core_dns(&ctx, &etcd_cfg).await;
    let configured = state.cells.cfg.dns_config.read().as_ref().expect("the store stays").clone();
    assert!(Arc::ptr_eq(&store, &configured), "the existing store is retained by identity");
}

#[tokio::test]
async fn a_core_dns_that_cannot_connect_leaves_no_dns_store() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let state = state_with_domains();
    with_etcd(&state);
    ConfigApplier::new(&state).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(state.cells.cfg.dns_config.read().is_none(), "an etcd that is not reachable gives no store");
}

#[test]
fn server_config_store_replaces_one_subsystem_and_ignores_an_absent_config() {
    let state = AppState::new();
    let applier = ConfigApplier::new(&state);
    let notify_key = config::KVS(vec![config::KV { key: "endpoint".into(), value: "old".into(), ..Default::default() }]);
    let site_key = config::KVS(vec![config::KV { key: "name".into(), value: "preserved".into(), ..Default::default() }]);
    let notify_values = HashMap::from([("_".to_string(), notify_key.clone())]);
    let site_values = HashMap::from([("_".to_string(), site_key.clone())]);
    let incoming_values = HashMap::from([(
        "_".to_string(),
        config::KVS(vec![config::KV { key: "endpoint".into(), value: "new".into(), ..Default::default() }]),
    )]);
    let mut incoming = config::Config::default();
    incoming.insert(config::NOTIFY_WEBHOOK_SUB_SYS.to_string(), incoming_values.clone());

    assert!(state.cells.cfg.server_config.read().is_none());
    applier.store_server_config(&incoming, config::NOTIFY_WEBHOOK_SUB_SYS);
    assert!(state.cells.cfg.server_config.read().is_none());

    let mut initial = config::Config::default();
    initial.insert(config::NOTIFY_WEBHOOK_SUB_SYS.to_string(), notify_values);
    initial.insert(config::SITE_SUB_SYS.to_string(), site_values.clone());
    applier.set_server_config(initial);
    applier.store_server_config(&incoming, config::NOTIFY_WEBHOOK_SUB_SYS);

    let current = state.cells.cfg.server_config.read();
    let current = current.as_ref().expect("set_server_config installs a config");
    assert_eq!(current.get(config::NOTIFY_WEBHOOK_SUB_SYS), Some(&incoming_values));
    assert_eq!(current.get(config::SITE_SUB_SYS), Some(&site_values));
    assert_ne!(
        current[config::NOTIFY_WEBHOOK_SUB_SYS]["_"],
        notify_key,
        "the selected subsystem is replaced",
    );
    assert_eq!(current[config::SITE_SUB_SYS]["_"], site_key);
}

#[test]
fn init_help_exposes_feature_specific_keys_environment_names_and_lookup_errors() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    s3lite_config_svc::init_help(state.host_ports());

    let before = s3lite_config_svc::get_help("", "", false).unwrap();
    assert!(!before.keys_help.iter().any(|entry| entry.key == config::STORAGE_CLASS_SUB_SYS));
    assert!(s3lite_config_svc::get_help(config::STORAGE_CLASS_SUB_SYS, "", false).is_err());

    let site_name = s3lite_config_svc::get_help(config::SITE_SUB_SYS, "name", false).unwrap();
    assert_eq!(site_name.sub_sys, config::SITE_SUB_SYS);
    assert_eq!(site_name.keys_help[0].key, "name");
    let site_env = s3lite_config_svc::get_help(config::SITE_SUB_SYS, "name", true).unwrap();
    assert_eq!(site_env.keys_help[0].key, "S3LITE_SITE_NAME");
    let unknown_key = s3lite_config_svc::get_help(config::SITE_SUB_SYS, "unknown", false);
    assert!(unknown_key.err().expect("unknown key is rejected").to_string().contains("unknown key"));
    let unknown_system = s3lite_config_svc::get_help("missing-subsystem", "", false);
    assert!(unknown_system.err().expect("unknown sub-system is rejected").to_string().contains("unknown sub-system"));

    state.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    s3lite_config_svc::init_help(state.host_ports());
    let after = s3lite_config_svc::get_help("", "", false).unwrap();
    assert!(after.keys_help.iter().any(|entry| entry.key == config::STORAGE_CLASS_SUB_SYS));
    assert!(s3lite_config_svc::get_help(config::STORAGE_CLASS_SUB_SYS, "", false).is_ok());
}

#[test]
fn legacy_normalization_removes_null_members_and_keeps_array_positions() {
    use serde_json::json;

    let mut old = json!({
        "version": "33",
        "region": null,
        "notify": {
            "webhook": null,
            "nsq": {"legacy": {"queueDir": null, "queueLimit": 0, "enable": false}},
        },
        "compress": {"extensions": [null, {"value": ".json", "comment": null}, []]},
        "empty": {"unset": null},
    });

    s3lite_config_svc::strip_json_nulls(&mut old);

    assert_eq!(old, json!({
        "version": "33",
        "notify": {"nsq": {"legacy": {"queueLimit": 0, "enable": false}}},
        "compress": {"extensions": [null, {"value": ".json"}, []]},
        "empty": {},
    }));

    let mut array = json!([null, {"unset": null}, [null], "text", 0, false]);
    s3lite_config_svc::strip_json_nulls(&mut array);
    assert_eq!(array, json!([null, {}, [null], "text", 0, false]));
}
