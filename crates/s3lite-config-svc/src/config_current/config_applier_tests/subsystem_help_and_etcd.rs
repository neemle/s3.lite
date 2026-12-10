use super::*;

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
