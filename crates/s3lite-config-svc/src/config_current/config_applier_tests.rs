//! The CoreDNS lookup of the first configuration load, which needs an etcd client: here one over a backend that answers
//! nothing, so that the lookup meets a store that is there or fails to connect, without a cluster.
use s3lite_ctx::Ctx;
use crate::internal::config::{self, dns};
use crate::cmd::{AppState, ConfigApplier, ExpiryFigures, ExpiryStateHandle, HubAny, TransitionStateHandle};
use crate::config_storage_fixture_tests::ConfigObjects;
use std::sync::Arc;
use anyhow::{Result, anyhow};
use s3lite_etcd::internal::config::etcd;
use s3lite_kernel::domain::kernel::set;
use s3lite_etcd::{EtcdClient, KvBackend, RawWatch};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use super::super::etcd_connector::EtcdConnector;
use super::super::help_sub::validate_sub_sys_config_with;
use s3lite_etcd::EtcdConfig;

fn settings_with(subsystem: &str, key: &str, value: &str) -> config::Config {
    let mut cfg = config::Config::default();
    cfg.entry(subsystem.into()).or_default().entry(config::DEFAULT.into()).or_default().set(key, value);
    cfg
}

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

#[derive(Default)]
struct WorkerCount(AtomicI32);

impl HubAny for WorkerCount {
    fn hub_as_any(&self) -> &dyn std::any::Any { self }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
}

impl ExpiryStateHandle for WorkerCount {
    fn figures(&self) -> ExpiryFigures {
        ExpiryFigures { workers: self.0.load(Ordering::SeqCst), ..Default::default() }
    }

    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        self.0.store(worker_count, Ordering::SeqCst);
    }
}

impl TransitionStateHandle for WorkerCount {
    fn pending_tasks(&self) -> usize { 0 }
    fn active_tasks(&self) -> i64 { 0 }
    fn missed_immediate_tasks(&self) -> i64 { 0 }

    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        self.0.store(worker_count, Ordering::SeqCst);
    }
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

struct Silent;

#[async_trait::async_trait]
impl KvBackend for Silent {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }
    async fn range(&self, _key: Vec<u8>, _prefix: bool, _keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        Err(anyhow!("silent"))
    }
    async fn put(&self, _key: Vec<u8>, _value: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn delete(&self, _key: Vec<u8>, _prefix: bool) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn grant(&self, _ttl: i64) -> Result<i64> {
        Err(anyhow!("silent"))
    }
    async fn revoke(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn keep_alive(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn watch(&self, _prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        Err(anyhow!("silent"))
    }
    async fn lock(&self, _name: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
}

struct PresentDnsStore;

#[async_trait::async_trait]
impl dns::Store for PresentDnsStore {
    async fn put(&self, _bucket: &str) -> Result<()> { Ok(()) }
    async fn get_value(&self, _bucket: &str) -> Result<Vec<dns::SrvRecord>> { Ok(Vec::new()) }
    async fn delete(&self, _bucket: &str) -> Result<()> { Ok(()) }
    async fn list_all(&self) -> Result<HashMap<String, Vec<dns::SrvRecord>>> { Ok(HashMap::new()) }
    async fn delete_record(&self, _record: dns::SrvRecord) -> Result<()> { Ok(()) }
    async fn close(&self) -> Result<()> { Ok(()) }
    fn string(&self) -> String { "in-memory DNS store".to_string() }
}

fn state_with_domains() -> AppState {
    let state = AppState::new();
    *state.cells.rt.domain_names.write() = vec!["example.com".to_string()];
    let mut addresses = set::new_string_set();
    addresses.add_entry("127.0.0.1".to_string());
    *state.cells.rt.domain_i_ps.write() = addresses;
    state
}

fn with_etcd(state: &AppState) {
    *state.cells.cfg.etcd_client.write() = Some(Arc::new(EtcdClient::with_backend(Arc::new(Silent), "")));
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
    let _help = crate::HELP_REGISTRY_TEST_LOCK.lock().unwrap();
    let state = AppState::new();
    crate::config_current::init_help(state.host_ports());

    let before = crate::config_current::get_help("", "", false).unwrap();
    assert!(!before.keys_help.iter().any(|entry| entry.key == config::STORAGE_CLASS_SUB_SYS));
    assert!(crate::config_current::get_help(config::STORAGE_CLASS_SUB_SYS, "", false).is_err());

    let site_name = crate::config_current::get_help(config::SITE_SUB_SYS, "name", false).unwrap();
    assert_eq!(site_name.sub_sys, config::SITE_SUB_SYS);
    assert_eq!(site_name.keys_help[0].key, "name");
    let site_env = crate::config_current::get_help(config::SITE_SUB_SYS, "name", true).unwrap();
    assert_eq!(site_env.keys_help[0].key, "S3LITE_SITE_NAME");
    let unknown_key = crate::config_current::get_help(config::SITE_SUB_SYS, "unknown", false);
    assert!(unknown_key.err().expect("unknown key is rejected").to_string().contains("unknown key"));
    let unknown_system = crate::config_current::get_help("missing-subsystem", "", false);
    assert!(unknown_system.err().expect("unknown sub-system is rejected").to_string().contains("unknown sub-system"));

    state.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    crate::config_current::init_help(state.host_ports());
    let after = crate::config_current::get_help("", "", false).unwrap();
    assert!(after.keys_help.iter().any(|entry| entry.key == config::STORAGE_CLASS_SUB_SYS));
    assert!(crate::config_current::get_help(config::STORAGE_CLASS_SUB_SYS, "", false).is_ok());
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

    crate::strip_json_nulls(&mut old);

    assert_eq!(old, json!({
        "version": "33",
        "notify": {"nsq": {"legacy": {"queueLimit": 0, "enable": false}}},
        "compress": {"extensions": [null, {"value": ".json"}, []]},
        "empty": {},
    }));

    let mut array = json!([null, {"unset": null}, [null], "text", 0, false]);
    crate::strip_json_nulls(&mut array);
    assert_eq!(array, json!([null, {}, [null], "text", 0, false]));
}

#[test]
fn named_webhook_help_uses_subsystem_keys_and_explicit_enable() {
    let _help = crate::HELP_REGISTRY_TEST_LOCK.lock().unwrap();
    let state = AppState::new();
    crate::config_current::init_help(state.host_ports());
    let named = format!("{}:reports", config::NOTIFY_WEBHOOK_SUB_SYS);
    for (env_only, expected) in [
        (false, ["enable", "endpoint"]),
        (true, ["S3LITE_NOTIFY_WEBHOOK_ENABLE", "S3LITE_NOTIFY_WEBHOOK_ENDPOINT"]),
    ] {
        let help = crate::config_current::get_help(&named, "endpoint", env_only).unwrap();
        assert_eq!(help.sub_sys, config::NOTIFY_WEBHOOK_SUB_SYS);
        assert!(help.multiple_targets);
        let keys: Vec<_> = help.keys_help.iter().map(|item| item.key.as_str()).collect();
        assert_eq!(keys, expected);
        let (enable, endpoint) = (&help.keys_help[0], &help.keys_help[1]);
        assert_eq!((enable.type_.as_str(), endpoint.type_.as_str()), ("on|off", "url"));
        assert!(!enable.optional && !endpoint.optional);
    }

    let legacy = crate::config_current::get_help(config::REGION_SUB_SYS, "name", false).unwrap();
    assert!(legacy.description.starts_with("[DEPRECATED"));
    assert!(!legacy.multiple_targets);
    assert_eq!(legacy.keys_help[0].key, "name");
}

#[tokio::test]
async fn subsystem_validation_preserves_typed_missing_storage_and_invalid_config() {
    use s3lite_types::domain::types::PeerError;

    let state = AppState::new();
    let ctx = Ctx::background();
    let mut input = config::Config::default();
    let error = crate::config_current::validate_sub_sys_config(&state, &ctx, &input, config::STORAGE_CLASS_SUB_SYS, None)
        .await.unwrap_err();
    assert_eq!(error.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));

    let mut compression = config::KVS::default();
    compression.set("unknown_setting", "ordinary-value");
    input.insert(config::COMPRESSION_SUB_SYS.into(), HashMap::from([(config::DEFAULT.into(), compression)]));
    let error = crate::config_current::validate_sub_sys_config(&state, &ctx, &input, config::COMPRESSION_SUB_SYS, None)
        .await.unwrap_err();
    let typed = error.downcast_ref::<config::ErrConfigGeneric>().expect("invalid configuration key");
    assert!(typed.to_string().contains("unknown_setting"));
    assert!(typed.to_string().contains(config::COMPRESSION_SUB_SYS));
    assert!(crate::config_current::validate_sub_sys_config(&state, &ctx, &input, "other", None).await.is_ok());
}

#[tokio::test]
async fn a_disabled_etcd_subsystem_validates_without_installing_a_client() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let settings = config::Config::default();

    crate::config_current::validate_config(&state, &ctx, &settings, config::ETCD_SUB_SYS)
        .await
        .unwrap();

    assert!(state.cells.cfg.etcd_client.read().is_none());
}

#[tokio::test]
async fn an_unrecognized_etcd_key_leaves_the_installed_client_intact() {
    let state = state_with_domains();
    with_etcd(&state);
    let installed = state.cells.cfg.etcd_client.read().clone().unwrap();
    let mut subsystem = config::KVS::default();
    subsystem.set("endpoint", "https://store.example:2379");
    let mut settings = config::Config::default();
    settings.insert(config::ETCD_SUB_SYS.into(), HashMap::from([(config::DEFAULT.into(), subsystem)]));

    let parsed = ConfigApplier::new(&state).lookup_etcd(&Ctx::background(), &settings).await;

    assert!(!parsed.enabled);
    let retained = state.cells.cfg.etcd_client.read();
    assert!(Arc::ptr_eq(retained.as_ref().unwrap(), &installed));
}

const ETCD_ENDPOINT: &str = "https://etcd.example:2379";
const ETCD_NAMESPACE: &str = "/tenant/";

#[derive(Default)]
struct EtcdConnections {
    calls: Mutex<Vec<(Vec<String>, String)>>,
    refused_prefix: Option<&'static str>,
}

#[async_trait::async_trait]
impl EtcdConnector for EtcdConnections {
    async fn connect(&self, settings: &EtcdConfig, prefix: &str) -> Result<EtcdClient> {
        self.calls.lock().unwrap().push((settings.endpoints.clone(), prefix.into()));
        if self.refused_prefix == Some(prefix) {
            return Err(std::io::Error::from(ErrorKind::ConnectionRefused).into());
        }
        Ok(EtcdClient::with_backend(Arc::new(Silent), prefix))
    }
}

fn etcd_settings(endpoint: &str) -> config::Config {
    let mut subsystem = config::KVS::default();
    subsystem.set("endpoints", endpoint);
    subsystem.set("path_prefix", ETCD_NAMESPACE);
    let mut settings = config::Config::default();
    settings.insert(config::ETCD_SUB_SYS.into(), HashMap::from([(config::DEFAULT.into(), subsystem)]));
    settings
}

#[tokio::test]
async fn enabled_etcd_installs_a_client_and_connects_core_dns_without_the_tenant_prefix() {
    let state = state_with_domains();
    let ctx = Ctx::background();
    let connector = EtcdConnections::default();
    let parsed = ConfigApplier::new(&state)
        .lookup_etcd_with(&ctx, &etcd_settings(ETCD_ENDPOINT), &connector)
        .await;

    assert!(parsed.enabled);
    assert_eq!(parsed.path_prefix, ETCD_NAMESPACE);
    assert!(state.cells.cfg.etcd_client.read().is_some());
    assert!(state.cells.cfg.dns_config.read().is_some());
    assert_eq!(*connector.calls.lock().unwrap(), [
        (vec![ETCD_ENDPOINT.to_owned()], ETCD_NAMESPACE.to_owned()),
        (vec![ETCD_ENDPOINT.to_owned()], String::new()),
    ]);
}

#[tokio::test]
async fn refusing_etcd_clears_the_stale_client_and_does_not_connect_core_dns() {
    let state = state_with_domains();
    with_etcd(&state);
    let ctx = Ctx::background();
    let connector = EtcdConnections { refused_prefix: Some(ETCD_NAMESPACE), ..Default::default() };

    let parsed = ConfigApplier::new(&state)
        .lookup_etcd_with(&ctx, &etcd_settings(ETCD_ENDPOINT), &connector)
        .await;

    assert!(parsed.enabled, "the settings are valid although the server refused the connection");
    assert!(state.cells.cfg.etcd_client.read().is_none());
    assert!(state.cells.cfg.dns_config.read().is_none());
    assert_eq!(*connector.calls.lock().unwrap(), [
        (vec![ETCD_ENDPOINT.to_owned()], ETCD_NAMESPACE.to_owned()),
    ]);
}

#[tokio::test]
async fn an_unreachable_core_dns_does_not_clear_the_installed_etcd_client() {
    let state = state_with_domains();
    let ctx = Ctx::background();
    let connector = EtcdConnections { refused_prefix: Some(""), ..Default::default() };

    ConfigApplier::new(&state)
        .lookup_etcd_with(&ctx, &etcd_settings(ETCD_ENDPOINT), &connector)
        .await;

    assert!(state.cells.cfg.etcd_client.read().is_some());
    assert!(state.cells.cfg.dns_config.read().is_none());
    assert_eq!(connector.calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn validation_probes_etcd_and_propagates_a_refusal_without_replacing_the_active_client() {
    let state = AppState::new();
    with_etcd(&state);
    let active = state.cells.cfg.etcd_client.read().clone().unwrap();
    let ctx = Ctx::background();
    let settings = etcd_settings(ETCD_ENDPOINT);
    let ready = EtcdConnections::default();
    validate_sub_sys_config_with(&state, &ctx, &settings, config::ETCD_SUB_SYS, None, &ready)
        .await
        .unwrap();
    assert_eq!(*ready.calls.lock().unwrap(), [
        (vec![ETCD_ENDPOINT.to_owned()], ETCD_NAMESPACE.to_owned()),
    ]);

    let refused = EtcdConnections { refused_prefix: Some(ETCD_NAMESPACE), ..Default::default() };
    let error = validate_sub_sys_config_with(&state, &ctx, &settings, config::ETCD_SUB_SYS, None, &refused)
        .await
        .unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), ErrorKind::ConnectionRefused);
    assert!(Arc::ptr_eq(state.cells.cfg.etcd_client.read().as_ref().unwrap(), &active));
}

#[tokio::test]
async fn validation_rejects_an_invalid_etcd_endpoint_before_connecting() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let connector = EtcdConnections::default();
    let settings = etcd_settings("file:///tmp/not-etcd");

    let result = validate_sub_sys_config_with(&state, &ctx, &settings, config::ETCD_SUB_SYS, None, &connector).await;

    assert!(result.is_err());
    assert!(connector.calls.lock().unwrap().is_empty());
    assert!(state.cells.cfg.etcd_client.read().is_none());
}
