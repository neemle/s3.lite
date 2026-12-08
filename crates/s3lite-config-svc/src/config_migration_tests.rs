use crate::cmd::AppState;
use crate::config_storage_fixture_tests::ConfigObjects;
use crate::internal::config;
use crate::{
    SYS_CONFIG_FILE, SYS_CONFIG_PREFIX, ServerConfigV33, get_valid_config_with,
    init_config_with, new_config_sys_with, read_config_without_migrate_with, upgrade_to_latest_version,
};
use s3lite_auth::auth::Credentials;
use s3lite_ctx::Ctx;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_types::cmd::StorageError;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::UNIX_EPOCH;

pub(super) struct ConfigDirectory(pub(super) PathBuf);

impl ConfigDirectory {
    pub(super) fn new(state: &AppState) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-config-test-{}", crate::must_get_uuid()));
        std::fs::create_dir(&path).unwrap();
        let mut directory = (**state.cells.rt.config_dir.read()).clone();
        directory.path = path.to_string_lossy().into_owned();
        *state.cells.rt.config_dir.write() = Arc::new(directory);
        Self(path)
    }
}

impl Drop for ConfigDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn config_key() -> String {
    format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")
}

#[tokio::test]
async fn a_deprecated_local_config_preserves_its_region_and_credentials_unless_env_wins() {
    let state = AppState::new();
    let directory = ConfigDirectory::new(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    assert_eq!(crate::get_config_file(state.host_ports()), directory.0.join(SYS_CONFIG_FILE).to_string_lossy());
    let old = ServerConfigV33 {
        version: "32".into(),
        region: "us-test-2".into(),
        credential: Credentials { access_key: "old-owner".into(), secret_key: "old-owner-password".into(), ..Default::default() },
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

#[tokio::test]
async fn v33_ldap_migration_keeps_the_service_account_and_validates_offline() {
    use crate::config_environment_tests::{CHILD_CASE, isolated_test};

    const BIND_PASSWORD: &str = "fixture-ldap-migration-password";
    if std::env::var_os(CHILD_CASE).is_none() {
        let name = "config_migration_tests::v33_ldap_migration_keeps_the_service_account_and_validates_offline";
        let output = isolated_test(name, "v33-ldap-migration").output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stdout.contains(BIND_PASSWORD) && !stderr.contains(BIND_PASSWORD), "migration logged the bind password");
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(stdout.contains("1 passed"));
        return;
    }

    let legacy = serde_json::json!({
        "version": "33",
        "ldapserverconfig": {
            "enabled": true,
            "serverAddr": "directory.example.org:636",
            "lookupBindDN": "cn=bind,dc=example,dc=org",
            "lookupBindPassword": BIND_PASSWORD,
            "userDNSearchBaseDN": "ou=people,dc=example,dc=org",
            "userDNSearchFilter": "(uid=%s)",
            "groupSearchBaseDN": "ou=groups,dc=example,dc=org",
            "groupSearchFilter": "(member=%d)"
        }
    });
    let state = AppState::new();
    let _directory = ConfigDirectory::new(&state);
    let store = ConfigObjects::default();
    store.insert(&config_key(), serde_json::to_vec(&legacy).unwrap(), UNIX_EPOCH);
    let current = read_config_without_migrate_with(&state, &Ctx::background(), &store).await.unwrap();
    let saved = current.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT);
    let mut ldap = xldap::Config::default().ldap;
    ldap.enabled = xldap::enabled(saved);
    ldap.server_addr = saved.get_value("server_addr");
    ldap.lookup_bind_dn = saved.get_value("lookup_bind_dn");
    ldap.lookup_bind_password = saved.get_value("lookup_bind_password");
    ldap.user_dn_search_base_dist_name = saved.get_value("user_dn_search_base_dn");
    ldap.user_dn_search_filter = saved.get_value("user_dn_search_filter");
    ldap.group_search_base_dist_name = saved.get_value("group_search_base_dn");
    ldap.group_search_filter = saved.get_value("group_search_filter");

    assert!(ldap.enabled);
    assert_eq!(ldap.lookup_bind_dn, "cn=bind,dc=example,dc=org");
    assert!(ldap.lookup_bind_password == BIND_PASSWORD, "the LDAP bind password was not preserved");
    assert_eq!(ldap.user_dn_search_base_dist_name, "ou=people,dc=example,dc=org");
    assert_eq!(ldap.user_dn_search_filter, "(uid=%s)");
    assert!(!format!("{current:#?}").contains(BIND_PASSWORD), "config Debug exposed the bind password");
    assert!(!format!("{saved:?}").contains(BIND_PASSWORD), "LDAP settings Debug exposed the bind password");

    let validation = ldap.validate_offline();
    assert!(!format!("{validation:?} {validation}").contains(BIND_PASSWORD));
    assert!(validation.is_ok(), "expected the migrated settings to validate");
    ldap.user_dn_search_filter = "(uid=literal)".into();
    let error = ldap.validate_offline();
    assert!(!error.is_ok());
    assert!(!format!("{error:?} {error}").contains(BIND_PASSWORD));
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
    let current = crate::migrate_to_current_config(&old).unwrap();
    let fields: Vec<_> = current.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT).iter()
        .map(|pair| (pair.key.as_str(), pair.value.as_str()))
        .collect();
    assert_eq!(fields, [
        ("server_addr", "directory.example.org:636"),
        ("group_search_filter", "(member=%d)"),
        ("group_search_base_dn", "ou=groups,dc=example,dc=org"),
    ]);

    old.ldap_server_config.enabled = false;
    let disabled = crate::migrate_to_current_config(&old).unwrap();
    assert!(!xldap::enabled(disabled.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT)));
}

#[test]
fn earlier_config_versions_receive_their_original_default_groups() {
    let mut v29 = ServerConfigV33 { version: "29".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v29);
    assert_eq!(v29.version, "33");
    assert!(!v29.compression.enabled && !v29.compression.extensions.is_empty() && !v29.compression.mime_types.is_empty());

    let mut v30 = ServerConfigV33 { version: "30".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v30);
    assert_eq!(v30.version, "33");
    assert!(v30.policy.opa.url.is_some());
    assert!(v30.policy.opa.auth_token.is_empty());

    let mut v31 = ServerConfigV33 { version: "31".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v31);
    assert_eq!(v31.version, "33");
    assert!(!v31.notify.nsq["1"].enable);
}

#[test]
fn migration_preserves_the_enabled_legacy_logger_and_notification_targets() {
    use s3lite_kernel::domain::kernel::net::{parse_host, parse_httpurl, parse_url};
    use s3lite_notify::internal::event::target;

    let mut previous = ServerConfigV33::default();
    let id = "events";
    let webhook = crate::internal::logger::target::http::Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/events").unwrap()),
        ..Default::default()
    };
    previous.logger.http.insert(id.into(), webhook.clone());
    previous.logger.audit_webhook.insert(id.into(), webhook);
    previous.notify.amqp.insert(id.into(), target::AMQPArgs {
        enable: true, url: "amqp://broker.example:5672".into(), ..Default::default()
    });
    previous.notify.elasticsearch.insert(id.into(), target::ElasticsearchArgs {
        enable: true, format: "access".into(), index: "events".into(),
        url: parse_httpurl("https://search.example:9200").unwrap(), ..Default::default()
    });
    previous.notify.kafka.insert(id.into(), target::KafkaArgs {
        enable: true, brokers: vec![parse_host("broker.example:9092").unwrap()], topic: "events".into(), ..Default::default()
    });
    previous.notify.mqtt.insert(id.into(), target::MQTTArgs {
        enable: true, broker: parse_url("tcp://broker.example:1883").unwrap(), topic: "events".into(), ..Default::default()
    });
    previous.notify.my_sql.insert(id.into(), target::MySQLArgs {
        enable: true, format: "access".into(), dsn: "events@tcp(db.example:3306)/events".into(),
        table: "events".into(), ..Default::default()
    });
    previous.notify.nats.insert(id.into(), target::NATSArgs {
        enable: true, address: parse_host("broker.example:4222").unwrap(), subject: "events".into(), ..Default::default()
    });
    previous.notify.nsq.insert(id.into(), target::NSQArgs {
        enable: true, nsqd_address: parse_host("broker.example:4150").unwrap(), topic: "events".into(), ..Default::default()
    });
    previous.notify.postgre_sql.insert(id.into(), target::PostgreSQLArgs {
        enable: true, format: "access".into(), connection_string: "host=db.example port=5432 dbname=events user=events".into(),
        table: "events".into(), ..Default::default()
    });
    previous.notify.redis.insert(id.into(), target::RedisArgs {
        enable: true, format: "access".into(), addr: parse_host("broker.example:6379").unwrap(), key: "events".into(), ..Default::default()
    });
    previous.notify.webhook.insert(id.into(), target::WebhookArgs {
        enable: true, endpoint: parse_httpurl("https://logs.example/events").unwrap(), ..Default::default()
    });

    let migrated = crate::migrate_to_current_config(&previous).unwrap();
    for (subsystem, key, expected) in [
        (config::LOGGER_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
        (config::AUDIT_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
        (config::NOTIFY_AMQP_SUB_SYS, "url", "amqp://broker.example:5672"),
        (config::NOTIFY_ES_SUB_SYS, "index", "events"),
        (config::NOTIFY_KAFKA_SUB_SYS, "topic", "events"),
        (config::NOTIFY_MQTT_SUB_SYS, "topic", "events"),
        (config::NOTIFY_MY_SQL_SUB_SYS, "table", "events"),
        (config::NOTIFY_NATS_SUB_SYS, "subject", "events"),
        (config::NOTIFY_NSQ_SUB_SYS, "topic", "events"),
        (config::NOTIFY_POSTGRES_SUB_SYS, "table", "events"),
        (config::NOTIFY_REDIS_SUB_SYS, "key", "events"),
        (config::NOTIFY_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
    ] {
        let target = migrated.kv(subsystem, id);
        assert_eq!(target.get_value(config::ENABLE), config::ENABLE_ON, "{subsystem}");
        assert_eq!(target.get_value(key), expected, "{subsystem}");
    }
}

#[test]
fn migration_reports_each_legacy_database_target_that_needs_a_connection_string() {
    use s3lite_notify::internal::{config::notify::LegacyDatabaseTargetError, event::target};

    let mut previous = ServerConfigV33::default();
    previous.notify.my_sql.insert("mysql".into(), target::MySQLArgs {
        enable: true, format: "access".into(), table: "events".into(), ..Default::default()
    });
    let error = crate::migrate_to_current_config(&previous).unwrap_err();
    assert!(s3lite_errkit::find::<_, LegacyDatabaseTargetError>(&error).is_some());
    assert!(error.to_string().contains(config::NOTIFY_MY_SQL_SUB_SYS));

    previous.notify.my_sql.clear();
    previous.notify.postgre_sql.insert("postgres".into(), target::PostgreSQLArgs {
        enable: true, format: "access".into(), table: "events".into(), ..Default::default()
    });
    let error = crate::migrate_to_current_config(&previous).unwrap_err();
    assert!(s3lite_errkit::find::<_, LegacyDatabaseTargetError>(&error).is_some());
    assert!(error.to_string().contains(config::NOTIFY_POSTGRES_SUB_SYS));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_unreadable_legacy_config_does_not_hide_the_backend_config() {
    use crate::config_environment_tests::{CHILD_CASE, assert_child_passed, isolated_test};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    if std::env::var_os(CHILD_CASE).is_none() {
        let state = AppState::new();
        let directory = ConfigDirectory::new(&state);
        let filename = directory.0.join(config_key());
        std::fs::create_dir_all(filename.parent().unwrap()).unwrap();
        std::fs::write(&filename, br#"{"version":"33"}"#).unwrap();
        std::fs::set_permissions(&filename, std::fs::Permissions::from_mode(0o000)).unwrap();

        let test = "config_migration_tests::an_unreadable_legacy_config_does_not_hide_the_backend_config";
        assert_child_passed(isolated_test(test, "unreadable-config").current_dir(&directory.0));
        return;
    }

    unsafe extern "C" {
        fn setfsuid(uid: u32) -> i32;
    }

    struct RestoreFsUser(u32);
    impl Drop for RestoreFsUser {
        fn drop(&mut self) {
            // Only the isolated test thread's filesystem credentials were changed.
            unsafe { setfsuid(self.0) };
        }
    }

    let state = AppState::new();
    let _directory = ConfigDirectory::new(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let key = config_key();
    store.insert(&key, br#"{"site":{"_":[{"key":"name","value":"backend-site"}]}}"#.to_vec(), UNIX_EPOCH);

    // In the root-owned development container, discard the filesystem capabilities while reading.
    // In an unprivileged runner the mode of the file already prevents reads.
    let owner = std::fs::metadata(&key).unwrap().uid();
    let restore = (owner == 0).then(|| RestoreFsUser(unsafe { setfsuid(65_534) } as u32));
    assert_eq!(std::fs::read(&key).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    let config = read_config_without_migrate_with(&state, &ctx, &store).await.unwrap();
    assert_eq!(config.kv(config::SITE_SUB_SYS, config::DEFAULT).get_value("name"), "backend-site");
    drop(restore);
}
