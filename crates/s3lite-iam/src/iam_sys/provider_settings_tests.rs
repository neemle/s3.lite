use super::provider_init::ProviderInit;
use super::startup_tests::register_identity_defaults;
use super::test_support::local_iam;
use crate::internal::config;
use crate::internal::config::identity::tls as xtls;
use crate::internal::config::policy::plugin as polplugin;
use s3lite_kernel::pkg::env as kernel_env;
use s3lite_kernel::pkg::envname;
use crate::pkg::net::parse_httpurl;
use crate::*;
use rand::{SeedableRng, rngs::StdRng};
use s3lite_ctx::Ctx;
use std::time::Duration;

#[test]
fn an_enabled_sts_tls_that_trusts_the_client_certificate_is_applied_and_called_out() {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            envname::drop_override(xtls::ENV_IDENTITY_TLS_ENABLED);
            envname::drop_override(xtls::ENV_IDENTITY_TLS_SKIP_VERIFY);
        }
    }
    let _serial = kernel_env::lock_set_env();
    let _restore = Restore;
    envname::override_var(xtls::ENV_IDENTITY_TLS_ENABLED, Some("on"));
    envname::override_var(xtls::ENV_IDENTITY_TLS_SKIP_VERIFY, Some("on"));

    let iam = local_iam();
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);

    providers.init_tls();

    let current = iam.sts_tls_config().read();
    assert!(current.enabled, "the STS TLS subsystem is loaded once it is enabled");
    assert!(current.insecure_skip_verify, "identity/tls:skip_verify is the key the code reads");
}

#[tokio::test(start_paused = true)]
async fn providers_that_stay_unconfigured_are_retried_and_never_half_installed() {
    register_identity_defaults();
    let app = Box::leak(Box::new(AppState::new()));
    let mut settings = config::new();
    for (subsystem, key, value) in [
        (config::IDENTITY_PLUGIN_SUB_SYS, "url", "https://["),
        (config::POLICY_PLUGIN_SUB_SYS, "url", "https://["),
    ] {
        settings.entry(subsystem.into()).or_default()
            .entry(config::DEFAULT.into()).or_default().set(key, value);
    }
    *app.cells.cfg.server_config.write() = Some(settings);
    let iam = new_iam_sys_with(AuthCtx::of(app));
    let ctx = Ctx::background();
    let mut rng = StdRng::seed_from_u64(29);

    let finished = tokio::time::timeout(Duration::from_millis(500), iam.wait_for_providers(&ctx, &mut rng)).await;

    assert!(finished.is_err(), "an endpoint that never answers leaves initialization retrying");
    assert!(iam.auth.authn_plugin().is_none(), "a plugin that was not probed is not installed");
    assert!(iam.auth.authz_plugin().is_none(), "a plugin that was not probed is not installed");
}

#[tokio::test]
async fn an_authorization_endpoint_the_lookup_already_verified_is_used_as_it_stands() {
    let iam = local_iam();
    let ctx = Ctx::background();
    let mut providers = ProviderInit::new(&iam, &ctx);
    providers.authz_ready = true;
    let endpoint = parse_httpurl("http://authorization.invalid/").unwrap();

    providers.wire_authz_plugin(polplugin::Args { url: Some(endpoint), ..Default::default() }).await;

    assert!(iam.auth.authz_plugin().is_some(), "a verified endpoint needs no legacy OPA settings to be wired");
}
