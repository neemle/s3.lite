use super::administration_tests::add_reader;
use super::provider_init::ProviderInit;
use super::test_support::{app_with_memory_iam, iam_before_first_load, stored_client, stored_iam_for};
use crate::internal::{arn, config};
use crate::internal::config::identity::{ldap, openid, plugin as identity_plugin};
use crate::internal::config::policy::plugin as policy_plugin;
use crate::*;
use rand::{SeedableRng, rngs::StdRng};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::Duration;

pub(super) fn register_identity_defaults() {
    static DEFAULTS: Once = Once::new();
    DEFAULTS.call_once(|| {
        config::register_default_kvs(HashMap::from([
            (config::IDENTITY_OPEN_ID_SUB_SYS.to_owned(), openid::DEFAULT_KVS.clone()),
            (config::IDENTITY_LDAP_SUB_SYS.to_owned(), ldap::DEFAULT_KVS.clone()),
            (config::IDENTITY_PLUGIN_SUB_SYS.to_owned(), identity_plugin::DEFAULT_KVS.clone()),
            (config::POLICY_PLUGIN_SUB_SYS.to_owned(), policy_plugin::DEFAULT_KVS.clone()),
        ]));
    });
}

#[tokio::test]
async fn invalid_provider_configuration_stays_pending_and_can_be_retried() {
    register_identity_defaults();
    let iam = super::test_support::local_iam();
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);
    let defaults = config::new();
    providers.server_config = defaults.clone();
    for (subsystem, key, value) in [
        (config::IDENTITY_OPEN_ID_SUB_SYS, "enable", "invalid"),
        (config::IDENTITY_LDAP_SUB_SYS, "server_addr", "directory.example:636"),
        (config::IDENTITY_LDAP_SUB_SYS, "tls_skip_verify", "invalid"),
        (config::IDENTITY_PLUGIN_SUB_SYS, "url", "https://["),
        (config::POLICY_PLUGIN_SUB_SYS, "url", "https://["),
        (config::POLICY_OPA_SUB_SYS, "url", "https://["),
    ] {
        providers.server_config.entry(subsystem.into()).or_default()
            .entry(config::DEFAULT.into()).or_default().set(key, value);
    }
    providers.attempt_pending().await;
    assert!(!providers.all_ready());
    assert!(!providers.openid_ready);
    assert!(!providers.ldap_ready);
    assert!(!providers.authn_ready);
    assert!(!providers.authz_ready);
    assert!(iam.auth.authn_plugin().is_none());
    assert!(iam.auth.authz_plugin().is_none());
    providers.log_waiting(Duration::from_secs(1));

    let invalid_settings = std::mem::replace(&mut providers.server_config, defaults);
    providers.attempt_pending().await;
    assert!(providers.all_ready());
    providers.log_waiting(Duration::from_secs(1));

    providers.server_config = invalid_settings;
    providers.attempt_pending().await;
    assert!(providers.all_ready(), "already initialized providers are left in place during retries");
    let queries: &dyn PolicyEntityQueries = &iam;
    assert_eq!(queries.iam_policy_claim_name_open_id(), "");
}

#[test]
fn invalid_tls_settings_leave_the_previous_certificate_configuration_in_place() {
    let iam = super::test_support::local_iam();
    iam.sts_tls_config().write().enabled = true;
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);
    providers.server_config.entry(config::IDENTITY_TLS_SUB_SYS.into()).or_default()
        .entry(config::DEFAULT.into()).or_default().set("skip_verification", "on");

    providers.init_tls();
    let current = iam.sts_tls_config().read();
    assert!(current.enabled);
    assert!(!current.insecure_skip_verify);
}

#[tokio::test]
async fn an_authenticated_key_can_load_from_storage_while_the_initial_reload_is_pending() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&writer, &ctx).await;
    let peer = iam_before_first_load(stored_client(&writer), SRV_USERS_SYS_TYPE.get());
    assert!(!peer.ready_for_decisions());
    assert!(!peer.identity_record("report-reader").unwrap().1);
    let (identity, valid) = peer.check_key(&ctx, "report-reader").await.unwrap();
    assert!(valid);
    assert_eq!(identity.credentials.access_key, "report-reader");
    assert!(peer.identity_record("report-reader").unwrap().1);
    assert!(!peer.ready_for_decisions());
    peer.load(&ctx, true).await.unwrap();
    assert!(peer.ready_for_decisions());
}

#[tokio::test]
async fn the_openid_config_handed_to_iam_closes_its_own_responses() {
    register_identity_defaults();
    let iam = super::test_support::local_iam();
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);
    providers.server_config = config::new();
    providers.attempt_pending().await;
    assert!(providers.openid_ready, "OpenID settings did not load");
    let openid = iam.open_id_config.read();
    assert!(openid.enabled, "an empty OpenID sub-system still loads a configuration");
    assert!(openid.close_resp_fn.is_none(), "IAM passes no response closer, so the OpenID client closes its own responses");
}

#[tokio::test]
async fn a_key_cache_miss_reports_an_unreadable_identity_then_recovers_after_repair() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let client = stored_client(&iam);
    let path = get_user_identity_path("report-reader", REG_USER);
    client.put(&path, b"{", None).await.unwrap();
    let failed = iam.check_key(&ctx, "report-reader").await;
    let Err(error) = failed else { panic!("unreadable identity was accepted") };
    assert!(s3lite_errkit::has(&error, &IamError::IAMNotInitialized));
    assert!(!iam.get_user(&ctx, "report-reader").await.1);

    client.delete(&path).await.unwrap();
    assert!(!iam.check_key(&ctx, "report-reader").await.unwrap().1);
    let writer = iam_before_first_load(client, SRV_USERS_SYS_TYPE.get());
    add_reader(&writer, &ctx).await;
    assert!(iam.check_key(&ctx, "report-reader").await.unwrap().1);
}

#[tokio::test(start_paused = true)]
async fn unconfigured_identity_providers_are_ready_without_a_directory_connection() {
    register_identity_defaults();
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.server_config.write() = Some(config::new());
    let iam = new_iam_sys_with(AuthCtx::of(app));
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);
    providers.init_tls();
    providers.attempt_pending().await;
    assert!(providers.openid_ready, "OpenID settings did not load");
    assert!(providers.ldap_ready, "LDAP settings did not load");
    assert!(providers.authn_ready, "AuthN settings did not load");
    assert!(providers.authz_ready, "AuthZ settings did not load");
    let mut rng = StdRng::seed_from_u64(71);
    tokio::time::timeout(Duration::from_secs(2), iam.wait_for_providers(&ctx, &mut rng)).await.unwrap();
    let settings: &dyn IdentityProviderSettings = &iam;
    assert!(!settings.ldap_config().read().enabled());
    assert!(!settings.open_id_config().read().provider_enabled());
    assert!(!settings.sts_tls_config().read().insecure_skip_verify);

    let prior_role = arn::new_iam_role_arn("former-provider", "us-east-1").unwrap();
    iam.roles_map.write().insert(prior_role, "read-reports".into());
    iam.print_iam_roles();
    iam.init_role_arns();
    assert!(iam.roles_map.read().is_empty());
    iam.print_iam_roles();
}

#[tokio::test]
async fn iam_roles_include_the_configured_openid_and_authentication_plugin_policies() {
    let iam = super::test_support::local_iam();
    let ctx = Ctx::background().child();
    let directory_role = arn::new_iam_role_arn("team-directory", "us-east-1").unwrap();
    let plugin_role = arn::new_iam_role_arn("reporting-plugin", "us-east-1").unwrap();
    {
        let mut openid = iam.open_id_config.write();
        openid.arn_provider_cfgs_map.insert(directory_role.clone(), Arc::new(openid::ProviderCfg {
            role_policy: "reports-read".into(), role_arn: directory_role.clone(), ..Default::default()
        }));
        openid.role_arn_policy_map.insert(directory_role.clone(), "reports-read".into());
    }
    let endpoint = "https://identity-plugin.example/verify".parse().unwrap();
    let plugin = identity_plugin::new(ctx.to_token(), identity_plugin::Args {
        url: Some(endpoint), role_policy: "reports-audit".into(), role_arn: plugin_role.clone(), ..Default::default()
    }).unwrap();
    iam.auth.iam.set_authn_plugin(Some(plugin));

    iam.init_role_arns();
    assert_eq!(iam.get_role_policy(&directory_role.string()).unwrap(), (directory_role, "reports-read".to_owned()));
    assert_eq!(iam.get_role_policy(&plugin_role.string()).unwrap(), (plugin_role, "reports-audit".to_owned()));
    ctx.cancel();
}

#[tokio::test]
async fn startup_recovers_the_site_replication_key_from_iam_storage() {
    let (app, iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    let options = NewServiceAccountOpts {
        access_key: SITE_REPLICATOR_SVC_ACC.into(),
        secret_key: "unit-site-replication-key".into(),
        allow_site_replicator_account: true,
        ..Default::default()
    };
    iam.new_service_account(&ctx, "unit-root", Vec::new(), options).await.unwrap();
    let replication_key = iam.auth.site_replicator_cred();
    assert!(!replication_key.is_valid());

    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    iam.load(&ctx, true).await.unwrap();
    assert_eq!(replication_key.secret_key.read().as_str(), "unit-site-replication-key");
    iam.load(&ctx, false).await.unwrap();
    assert_eq!(replication_key.secret_key.read().as_str(), "unit-site-replication-key");
}

#[tokio::test]
async fn a_corrupt_iam_format_reports_partial_initialization_and_can_be_repaired() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let client = stored_client(&iam);
    let mut rng = StdRng::seed_from_u64(77);
    let path = get_iam_format_file_path();
    client.put(&path, b"{", None).await.unwrap();
    assert!(!iam.save_format_with_retry(&ctx, &ctx, &mut rng).await);
    assert_eq!(client.get(&path).await.unwrap().unwrap(), b"{");

    client.delete(&path).await.unwrap();
    assert!(iam.save_format_with_retry(&ctx, &ctx, &mut rng).await);
    let mut format = new_iam_format_version1();
    iam.store().load_iam_config(&ctx, &mut format, &path).await.unwrap();
    assert_eq!(format.version, 1);
}

#[tokio::test(start_paused = true)]
async fn the_periodic_iam_refresh_loads_the_store_and_stops_when_canceled() {
    let iam = Arc::new(stored_iam_for(SRV_USERS_SYS_TYPE.get()).await);
    let ctx = Ctx::background().child();
    let runner = iam.clone();
    let run_ctx = ctx.clone();
    let task = tokio::spawn(async move { runner.periodic_routines(&run_ctx, Duration::from_secs(15)).await });
    let stats: &dyn IamRefreshStatistics = &*iam;
    tokio::time::timeout(Duration::from_secs(70), async {
        while stats.total_refresh_successes() < 3 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }).await.unwrap();
    ctx.cancel();
    task.await.unwrap();
    assert!(stats.total_refresh_successes() >= 3);
    assert_eq!(stats.total_refresh_failures(), 0);
}
#[test]
fn provider_readiness_waits_for_every_identity_provider_in_turn() {
    let iam = super::test_support::local_iam();
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);

    assert!(!providers.all_ready(), "nothing has been initialized");
    providers.openid_ready = true;
    assert!(!providers.all_ready(), "the directory has not answered");
    providers.ldap_ready = true;
    assert!(!providers.all_ready(), "the authentication plugin has not answered");
    providers.authn_ready = true;
    assert!(!providers.all_ready(), "the authorization plugin has not answered");
    providers.authz_ready = true;
    assert!(providers.all_ready(), "every provider has answered");
}

#[test]
fn the_report_of_a_failed_load_carries_every_cause() {
    let failed = |name: &str| anyhow::anyhow!("cause of {name}").context(format!("unable to load the policy doc `{name}`"));
    let report = |error: &anyhow::Error| crate::iam_sys::iam_sys_initialization::load_failure(error).to_string();
    let one = report(&failed("p"));
    assert!(one.ends_with("unable to load the policy doc `p`: cause of p"), "{one}");
    // the loaders of the object store hand over a set, whose own text names no cause
    let set = s3lite_errkit::ErrorSet::join([Some(failed("p")), None, Some(failed("q"))]).unwrap();
    let both = report(&set);
    assert!(both.contains("`p`: cause of p
") && both.ends_with("`q`: cause of q"), "{both}");
}
