use super::{AppState, ConfigDirectory, ConfigObjects, Credentials, Ctx, Ordering, SYS_CONFIG_FILE, ServerConfigV33, StorageError, UNIX_EPOCH, config, config_key, get_valid_config_with, init_config_with, new_config_sys_with, read_config_without_migrate_with, xldap};

#[tokio::test]
async fn a_deprecated_local_config_preserves_its_region_and_credentials_unless_env_wins() {
    let state = AppState::new();
    let directory = ConfigDirectory::new(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    assert_eq!(s3lite_config_svc::get_config_file(state.host_ports()), directory.0.join(SYS_CONFIG_FILE).to_string_lossy());
    let old = ServerConfigV33 {
        version: "32".into(),
        region: "us-test-2".into(),
        credential: Credentials { access_key: "old-owner".into(), secret_key: format!("owner-{}", std::process::id()), ..Default::default() },
        ..Default::default()
    };
    std::fs::write(directory.0.join(format!("{SYS_CONFIG_FILE}.deprecated")), serde_json::to_vec(&old).unwrap()).unwrap();

    let migrated = read_config_without_migrate_with(&state, &ctx, &store).await.unwrap();
    assert_eq!(config::lookup_site(migrated.kv(config::SITE_SUB_SYS, config::DEFAULT), migrated.kv(config::REGION_SUB_SYS, config::DEFAULT)).unwrap().region(), "us-test-2");
    assert_eq!(state.iam.active_cred.read().access_key, "old-owner");

    state.iam.cred_via_env.store(true, Ordering::SeqCst);
    state.iam.active_cred.write().access_key = "from-env".into();
    read_config_without_migrate_with(&state, &ctx, &store).await.unwrap();
    assert_eq!(state.iam.active_cred.read().access_key, "from-env");
}

#[tokio::test]
async fn syntactically_invalid_local_config_is_reported_by_config_startup() {
    let state = AppState::new();
    let directory = ConfigDirectory::new(&state);
    let store = ConfigObjects::default();
    std::fs::write(directory.0.join(SYS_CONFIG_FILE), b"{").unwrap();

    let error = init_config_with(&state, &store).await.unwrap_err();
    assert!(error.to_string().contains("unable to parse JSON schema"), "{error:#}");
    assert!(store.bytes(&config_key()).is_none());
    assert!(state.cells.cfg.server_config.read().is_none());
}

#[tokio::test]
async fn startup_reads_current_backend_config_and_recreates_a_missing_or_unreadable_document() {
    let state = Box::leak(Box::new(AppState::new()));
    let _directory = ConfigDirectory::new(state);
    let store = ConfigObjects::default();
    let key = config_key();
    let config_system = new_config_sys_with(state);
    config_system.initialize(&store).await.unwrap();
    assert!(state.cells.cfg.server_config.read().is_some());
    assert!(serde_json::from_slice::<config::Config>(&store.bytes(&key).unwrap()).is_ok());

    let current = serde_json::json!({"site":{"_":[{"key":"name","value":"test-site"}]}});
    store.insert(&key, serde_json::to_vec(&current).unwrap(), UNIX_EPOCH);
    config_system.initialize(&store).await.unwrap();
    assert_eq!(state.cells.cfg.site.read().name(), "test-site");
    assert_eq!(get_valid_config_with(state, &store).await.unwrap().kv(config::SITE_SUB_SYS, config::DEFAULT).get_value("name"), "test-site");

    store.insert(&key, b"damaged configuration".to_vec(), UNIX_EPOCH);
    config_system.initialize(&store).await.unwrap();
    assert!(serde_json::from_slice::<config::Config>(&store.bytes(&key).unwrap()).is_ok());
}

#[tokio::test]
async fn migration_propagates_backend_read_decryption_and_fresh_config_write_failures() {
    let state = AppState::new();
    let _directory = ConfigDirectory::new(&state);
    let ctx = Ctx::background();
    let mut store = ConfigObjects::default();
    store.read_failure = Some(StorageError::DiskAccessDenied);
    let error = read_config_without_migrate_with(&state, &ctx, &store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));

    store.read_failure = None;
    store.write_failure = Some(StorageError::DiskFull);
    let error = read_config_without_migrate_with(&state, &ctx, &store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskFull));

    let key = config_key();
    store.insert(&key, vec![255, 0], UNIX_EPOCH);
    assert!(read_config_without_migrate_with(&state, &ctx, &store).await.is_err());
    assert_eq!(store.bytes(&key).unwrap(), [255, 0]);
}

#[tokio::test]
async fn backend_legacy_config_normalizes_null_fields_before_migrating() {
    let state = AppState::new();
    let _directory = ConfigDirectory::new(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let legacy = br#"{"version":"31","region":"eu-test-4","notify":{"nsq":null},"ldapserverconfig":null}"#;
    store.insert(&config_key(), legacy.to_vec(), UNIX_EPOCH);

    let migrated = read_config_without_migrate_with(&state, &ctx, &store).await.unwrap();
    let site = config::lookup_site(migrated.kv(config::SITE_SUB_SYS, config::DEFAULT), migrated.kv(config::REGION_SUB_SYS, config::DEFAULT)).unwrap();
    assert_eq!(site.region(), "eu-test-4");
}

#[test]
fn v33_ldap_without_a_service_account_or_user_search_keeps_its_previous_settings() {
    let directory = serde_json::json!({
        "enabled": true,
        "serverAddr": "directory.example.org:636",
        "groupSearchBaseDN": "ou=groups,dc=example,dc=org",
        "groupSearchFilter": "(member=%d)"
    });
    let mut old: ServerConfigV33 = serde_json::from_value(serde_json::json!({
        "version": "33",
        "ldapserverconfig": directory,
    })).unwrap();
    let current = s3lite_config_svc::migrate_to_current_config(&old).unwrap();
    let fields: Vec<_> = current.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT).iter()
        .map(|pair| (pair.key.as_str(), pair.value.as_str()))
        .collect();
    assert_eq!(fields, [
        ("server_addr", "directory.example.org:636"),
        ("group_search_filter", "(member=%d)"),
        ("group_search_base_dn", "ou=groups,dc=example,dc=org"),
    ]);

    old.ldap_server_config.enabled = false;
    let disabled = s3lite_config_svc::migrate_to_current_config(&old).unwrap();
    assert!(!xldap::enabled(disabled.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT)));
}
