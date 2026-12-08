use super::*;
use crate::config_storage_fixture_tests::ConfigObjects;
use crate::pkg::ldapv3::Conn;
use s3lite_ctx::Ctx;
use s3lite_idp::internal::config::identity::ldap as xldap;
use std::cell::Cell;
use std::future::ready;
use std::io::{self, ErrorKind};
use std::sync::Arc;

#[tokio::test]
async fn disabled_ldap_validates_without_opening_a_connection() {
    let state = AppState::new();
    {
        // the keys of a subsystem are checked against the process-wide registry, which this test fills itself
        let _help = crate::HELP_REGISTRY_TEST_LOCK.lock().unwrap();
        crate::init_help(state.host_ports());
    }
    let ctx = Ctx::background();
    let config = config::Config::default();

    crate::validate_sub_sys_config(&state, &ctx, &config, config::IDENTITY_LDAP_SUB_SYS, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn local_configuration_groups_accept_default_settings() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let config = config::Config::default();

    for sub_sys in [
        config::SITE_SUB_SYS,
        config::API_SUB_SYS,
        config::BATCH_SUB_SYS,
        config::COMPRESSION_SUB_SYS,
        config::HEAL_SUB_SYS,
        config::SCANNER_SUB_SYS,
        config::IDENTITY_TLS_SUB_SYS,
        config::DRIVE_SUB_SYS,
    ] {
        let result = crate::validate_sub_sys_config(&state, &ctx, &config, sub_sys, None).await;
        assert!(result.is_ok(), "{sub_sys} should accept its defaults: {result:?}");
    }
}

#[test]
fn ldap_configs_with_a_lookup_error_are_rejected_before_dialing() {
    let state = AppState::new();
    let config = config::Config::default();
    let validator = SubSysValidator { app: &state, host: state.host_ports(), config: &config, obj_api: None };
    let lookup = |_: &mut config::Config, _: &AppState| {
        (xldap::Config::default(), Some(config::errorf("invalid LDAP server address").into()))
    };
    let open = |_: &crate::pkg::ldap::Config| panic!("a failed lookup must prevent the connection probe");

    let error = validator.validate_ldap_with(&LdapPort { lookup: &lookup, open: &open }).unwrap_err();

    assert!(s3lite_errkit::find::<_, config::ErrConfigGeneric>(&error).is_some(), "{error:#}");
}

#[test]
fn enabled_ldap_checks_the_configured_address_and_preserves_a_connection_error() {
    let state = AppState::new();
    let config = config::Config::default();
    let validator = SubSysValidator { app: &state, host: state.host_ports(), config: &config, obj_api: None };
    let lookup = |_: &mut config::Config, _: &AppState| {
        let mut parsed = xldap::Config::default();
        parsed.ldap.enabled = true;
        parsed.ldap.server_addr = "directory.example:389".into();
        (parsed, None)
    };
    let calls = Cell::new(0);
    let open = |parsed: &crate::pkg::ldap::Config| {
        assert_eq!(parsed.server_addr, "directory.example:389");
        assert!(parsed.enabled);
        calls.set(calls.get() + 1);
        Ok(Conn::default())
    };
    validator.validate_ldap_with(&LdapPort { lookup: &lookup, open: &open }).unwrap();
    assert_eq!(calls.get(), 1);

    let refused = |_: &crate::pkg::ldap::Config| Err(io::Error::from(ErrorKind::ConnectionRefused).into());
    let error = validator.validate_ldap_with(&LdapPort { lookup: &lookup, open: &refused }).unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::ConnectionRefused);
}

#[tokio::test]
async fn a_loaded_authorization_plugin_takes_precedence_over_legacy_opa() {
    let state = AppState::new();
    let mut config = config::Config::default();
    config.insert(config::POLICY_OPA_SUB_SYS.to_owned(), std::collections::HashMap::from([(
        config::DEFAULT.to_owned(),
        config::KVS(vec![config::KV {
            key: opa::URL.to_owned(),
            value: "not a policy URL".to_owned(),
            ..Default::default()
        }]),
    )]));
    let validator = SubSysValidator {
        app: &state, host: state.host_ports(), config: &config, obj_api: None,
    };
    let plugin = polplugin::Args {
        url: Some(s3lite_kernel::domain::kernel::net::parse_httpurl("https://authz.example/policy").unwrap()),
        ..Default::default()
    };

    validator.validate_policy_with(ready(Ok(plugin))).await.unwrap();
    assert!(validator.validate_policy_with(ready(Ok(polplugin::Args::default()))).await.is_err());
}

#[tokio::test]
async fn a_failed_authorization_plugin_probe_preserves_the_connection_error() {
    let state = AppState::new();
    let config = config::Config::default();
    let validator = SubSysValidator {
        app: &state, host: state.host_ports(), config: &config, obj_api: None,
    };

    let probe = ready(Err(io::Error::from(ErrorKind::ConnectionRefused).into()));
    let error = validator.validate_policy_with(probe).await.unwrap_err();

    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::ConnectionRefused);
}

#[tokio::test]
async fn the_validation_dispatcher_accepts_unconfigured_remote_subsystems_and_checks_configured_keys() {
    let _help = crate::HELP_REGISTRY_TEST_LOCK.lock().unwrap();
    let state = AppState::new();
    crate::init_help(state.host_ports());
    let ctx = Ctx::background();
    let settings = crate::new_server_config();
    for sub_sys in [
        config::IDENTITY_OPEN_ID_SUB_SYS,
        config::IDENTITY_PLUGIN_SUB_SYS,
        config::POLICY_PLUGIN_SUB_SYS,
        config::POLICY_OPA_SUB_SYS,
        config::LOGGER_WEBHOOK_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ] {
        let outcome = crate::validate_sub_sys_config(&state, &ctx, &settings, sub_sys, None).await;
        assert!(outcome.is_ok(), "{sub_sys}: {outcome:?}");
    }

    for sub_sys in [
        config::IDENTITY_OPEN_ID_SUB_SYS,
        config::IDENTITY_LDAP_SUB_SYS,
        config::IDENTITY_PLUGIN_SUB_SYS,
        config::POLICY_PLUGIN_SUB_SYS,
        config::LOGGER_WEBHOOK_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ] {
        let mut bad = config::Config::default();
        let target = bad.entry(sub_sys.into()).or_default().entry(config::DEFAULT.into()).or_default();
        target.set("unknown_setting", "value");
        if sub_sys == config::NOTIFY_WEBHOOK_SUB_SYS {
            target.set(config::ENABLE, config::ENABLE_ON);
        }
        let outcome = crate::validate_sub_sys_config(&state, &ctx, &bad, sub_sys, None).await;
        let error = outcome.expect_err(sub_sys);
        assert!(error.to_string().contains("unknown_setting"), "{sub_sys}: {error:#}");
    }

    let ctx = ctx.with_value(config::TargetsFromConfig(std::collections::HashMap::new()));
    crate::validate_sub_sys_config(&state, &ctx, &settings, config::NOTIFY_WEBHOOK_SUB_SYS, None).await.unwrap();
}

#[tokio::test]
async fn configured_storage_parity_must_fit_every_pool_in_the_layer() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let objects = ConfigObjects::default();
    let mut settings = config::Config::default();
    crate::validate_sub_sys_config(&state, &ctx, &settings, config::STORAGE_CLASS_SUB_SYS, Some(&objects)).await.unwrap();
    settings.entry(config::STORAGE_CLASS_SUB_SYS.into()).or_default()
        .entry(config::DEFAULT.into()).or_default().set("standard", "EC:4");
    let error = crate::validate_sub_sys_config(&state, &ctx, &settings, config::STORAGE_CLASS_SUB_SYS, Some(&objects)).await.unwrap_err();
    assert!(error.to_string().contains("parity"), "{error:#}");
}

#[tokio::test]
async fn validating_all_subsystems_requires_the_storage_layer_and_accepts_default_settings() {
    let _help = crate::HELP_REGISTRY_TEST_LOCK.lock().unwrap();
    let state = AppState::new();
    state.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    crate::init_help(state.host_ports());
    let ctx = Ctx::background();
    let settings = crate::new_server_config();

    let error = crate::validate_config(&state, &ctx, &settings, "").await.unwrap_err();
    assert_eq!(error.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));

    state.infra.objects.svc_set(Some(Arc::new(ConfigObjects::default())));
    crate::validate_config(&state, &ctx, &settings, "").await.unwrap();
}
