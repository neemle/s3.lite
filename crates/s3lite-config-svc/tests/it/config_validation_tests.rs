//! Validation of configuration sub-systems through the public dispatcher.
use s3lite_config_svc::cmd::AppState;
use s3lite_config_svc::internal::config;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::PeerError;
use std::sync::Arc;

use crate::config_storage_fixture_tests::ConfigObjects;

#[tokio::test]
async fn disabled_ldap_validates_without_opening_a_connection() {
    let state = AppState::new();
    {
        // the keys of a subsystem are checked against the process-wide registry, which this test fills itself
        let _help = crate::HELP_LOCK.lock().unwrap();
        s3lite_config_svc::init_help(state.host_ports());
    }
    let ctx = Ctx::background();
    let config = config::Config::default();

    s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &config, config::IDENTITY_LDAP_SUB_SYS, None)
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
        let result = s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &config, sub_sys, None).await;
        assert!(result.is_ok(), "{sub_sys} should accept its defaults: {result:?}");
    }
}


#[tokio::test]
async fn the_validation_dispatcher_accepts_unconfigured_remote_subsystems() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    s3lite_config_svc::init_help(state.host_ports());
    let ctx = Ctx::background();
    let settings = s3lite_config_svc::new_server_config();
    for sub_sys in [
        config::IDENTITY_OPEN_ID_SUB_SYS,
        config::IDENTITY_PLUGIN_SUB_SYS,
        config::POLICY_PLUGIN_SUB_SYS,
        config::POLICY_OPA_SUB_SYS,
        config::LOGGER_WEBHOOK_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ] {
        let outcome = s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &settings, sub_sys, None).await;
        assert!(outcome.is_ok(), "{sub_sys}: {outcome:?}");
    }

    let ctx = ctx.with_value(config::TargetsFromConfig(std::collections::HashMap::new()));
    s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &settings, config::NOTIFY_WEBHOOK_SUB_SYS, None).await.unwrap();
}

#[tokio::test]
async fn the_validation_dispatcher_checks_configured_keys() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    s3lite_config_svc::init_help(state.host_ports());
    let ctx = Ctx::background();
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
        let outcome = s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &bad, sub_sys, None).await;
        let error = outcome.expect_err(sub_sys);
        assert!(error.to_string().contains("unknown_setting"), "{sub_sys}: {error:#}");
    }
}

#[tokio::test]
async fn configured_storage_parity_must_fit_every_pool_in_the_layer() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let objects = ConfigObjects::default();
    let mut settings = config::Config::default();
    s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &settings, config::STORAGE_CLASS_SUB_SYS, Some(&objects)).await.unwrap();
    settings.entry(config::STORAGE_CLASS_SUB_SYS.into()).or_default()
        .entry(config::DEFAULT.into()).or_default().set("standard", "EC:4");
    let error = s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &settings, config::STORAGE_CLASS_SUB_SYS, Some(&objects)).await.unwrap_err();
    assert!(error.to_string().contains("parity"), "{error:#}");
}

#[tokio::test]
async fn validating_all_subsystems_requires_the_storage_layer_and_accepts_default_settings() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    state.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    s3lite_config_svc::init_help(state.host_ports());
    let ctx = Ctx::background();
    let settings = s3lite_config_svc::new_server_config();

    let error = s3lite_config_svc::validate_config(&state, &ctx, &settings, "").await.unwrap_err();
    assert_eq!(error.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));

    state.infra.objects.svc_set(Some(Arc::new(ConfigObjects::default())));
    s3lite_config_svc::validate_config(&state, &ctx, &settings, "").await.unwrap();
}

#[tokio::test]
async fn one_named_sub_system_is_validated_alone_and_incomplete_directory_settings_are_refused() {
    let _help = crate::HELP_LOCK.lock().unwrap();
    let state = AppState::new();
    s3lite_config_svc::init_help(state.host_ports());
    let ctx = Ctx::background();

    let mut settings = s3lite_config_svc::new_server_config();
    s3lite_config_svc::validate_config(&state, &ctx, &settings, config::SITE_SUB_SYS).await.unwrap();

    let directory = settings.entry(config::IDENTITY_LDAP_SUB_SYS.into()).or_default().entry(config::DEFAULT.into()).or_default();
    directory.set("server_addr", "127.0.0.1:1");
    let outcome = s3lite_config_svc::validate_config(&state, &ctx, &settings, config::IDENTITY_LDAP_SUB_SYS).await;
    assert!(outcome.is_err(), "a directory server without the settings to search it is refused");
}
