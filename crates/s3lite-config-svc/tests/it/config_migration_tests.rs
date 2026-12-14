use s3lite_config_svc::cmd::AppState;
use crate::config_storage_fixture_tests::ConfigObjects;
use s3lite_config_svc::internal::config;
use s3lite_config_svc::{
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

mod local_config_backend_migration;
mod legacy_config_migration;

pub(super) struct ConfigDirectory(pub(super) PathBuf);

impl ConfigDirectory {
    pub(super) fn new(state: &AppState) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-config-test-{}", s3lite_types::reloc::misc::must_get_uuid()));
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


/// The parent: writes a legacy file that cannot be read and runs the named test in a child beside it.
#[cfg(target_os = "linux")]
fn run_beside_an_unreadable_legacy_config(test: &str) {
    use crate::config_environment_tests::{assert_child_passed, isolated_test};
    use std::os::unix::fs::PermissionsExt;

    let state = AppState::new();
    let directory = ConfigDirectory::new(&state);
    let filename = directory.0.join(config_key());
    std::fs::create_dir_all(filename.parent().unwrap()).unwrap();
    std::fs::write(&filename, br#"{"version":"33"}"#).unwrap();
    std::fs::set_permissions(&filename, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_child_passed(isolated_test(test, "unreadable-config").current_dir(&directory.0));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_unreadable_legacy_config_does_not_hide_the_backend_config() {
    use crate::config_environment_tests::CHILD_CASE;
    use std::os::unix::fs::MetadataExt;

    if std::env::var_os(CHILD_CASE).is_none() {
        run_beside_an_unreadable_legacy_config("config_migration_tests::an_unreadable_legacy_config_does_not_hide_the_backend_config");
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
    let store = ConfigObjects::default();
    let key = config_key();
    store.insert(&key, br#"{"site":{"_":[{"key":"name","value":"backend-site"}]}}"#.to_vec(), UNIX_EPOCH);

    // In the root-owned development container, discard the filesystem capabilities while reading.
    // In an unprivileged runner the mode of the file already prevents reads.
    let owner = std::fs::metadata(&key).unwrap().uid();
    let restore = (owner == 0).then(|| RestoreFsUser(unsafe { setfsuid(65_534) } as u32));
    assert_eq!(std::fs::read(&key).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    let config = read_config_without_migrate_with(&state, &Ctx::background(), &store).await.unwrap();
    assert_eq!(config.kv(config::SITE_SUB_SYS, config::DEFAULT).get_value("name"), "backend-site");
    drop(restore);
}


const BIND_PASSWORD: &str = "fixture-ldap-migration-password";

/// The parent: runs the named test in a child and keeps the bind password out of what it printed.
fn run_without_logging_the_bind_password(test: &str) {
    let output = crate::config_environment_tests::isolated_test(test, "v33-ldap-migration").output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stdout.contains(BIND_PASSWORD) && !stderr.contains(BIND_PASSWORD), "migration logged the bind password");
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"));
}

/// The configuration that a node reads over a legacy document of version 33.
async fn migrated_v33_configuration() -> config::Config {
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
    read_config_without_migrate_with(&state, &Ctx::background(), &store).await.unwrap()
}

fn validate_without_exposing_the_password(mut ldap: s3lite_config_svc::pkg::ldap::Config) {
    let validation = ldap.validate_offline();
    assert!(!format!("{validation:?} {validation}").contains(BIND_PASSWORD));
    assert!(validation.is_ok(), "expected the migrated settings to validate");
    ldap.user_dn_search_filter = "(uid=literal)".into();
    let error = ldap.validate_offline();
    assert!(!error.is_ok());
    assert!(!format!("{error:?} {error}").contains(BIND_PASSWORD));
}

#[tokio::test]
async fn v33_ldap_migration_keeps_the_service_account_and_validates_offline() {
    if std::env::var_os(crate::config_environment_tests::CHILD_CASE).is_none() {
        let name = "config_migration_tests::v33_ldap_migration_keeps_the_service_account_and_validates_offline";
        run_without_logging_the_bind_password(name);
        return;
    }

    let current = migrated_v33_configuration().await;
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
    assert!(!format!("{current:#?}{saved:?}").contains(BIND_PASSWORD), "Debug exposed the bind password");
    validate_without_exposing_the_password(ldap);
}
