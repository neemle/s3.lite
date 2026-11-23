use crate::pkg::net as xnet;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use base64::Engine;
use chrono::DurationRound;
use sha1::Digest;
use tokio_util::sync::CancellationToken;
use crate::internal::{arn, config};
use crate::internal::config::endpoint::EndpointProbe;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
use crate::pkg::env;
use anyhow::anyhow;
use std::time::Duration;
use crate::internal::config::identity::plugin::config::constants::{AUTH_TOKEN, DEFAULT_KVS, ENV_IDENTITY_PLUGIN_AUTH_TOKEN, ENV_IDENTITY_PLUGIN_ROLE_ID, ENV_IDENTITY_PLUGIN_ROLE_POLICY, ENV_IDENTITY_PLUGIN_URL, MAX_VALIDITY_DURATION_SECONDS, MIN_VALIDITY_DURATION_SECONDS, ROLE_ID, ROLE_POLICY, URL};
use crate::internal::config::identity::plugin::config::args::Args;
use crate::internal::config::identity::plugin::config::plugin_metrics::PluginMetrics;
use crate::internal::config::identity::plugin::config::auth_n_plugin::AuthNPlugin;
use crate::internal::config::identity::plugin::config::plugin_settings::PluginSettings;
use crate::internal::config::identity::plugin::config::auth_n_success_response::AuthNSuccessResponse;

// Allows only Base64 URL encoding characters.
fn is_valid_role_id(role_id: &str) -> bool {
    role_id.chars().all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-')
}

// Enabled returns if AuthNPlugin is enabled.
pub fn enabled(kvs: &KVS) -> bool {
    kvs.get_value(URL) != ""
}

// pluginResourceID - the resource ID of the role ARN of a plugin: the given role ID or a hash of the plugin URL.
fn plugin_resource_id(plugin_url: &str, role_id: &str) -> Result<String> {
    let mut resource_id = String::from("idmp-");
    if role_id == "" {
        // We use a hash of the plugin URL so that the ARN remains
        // constant across restarts.
        let mut hasher = sha1::Sha1::new();
        hasher.update(plugin_url.as_bytes());
        let bs = hasher.finalize();
        resource_id += &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bs);
    } else {
        // Check that the roleID is restricted to URL safe characters
        // (base64 URL encoding chars).
        if !is_valid_role_id(role_id) {
            return Err(config::errorf("Role ID must match the regexp `^[a-zA-Z0-9_-]+$`"));
        }

        // Use the user provided ID here.
        resource_id += role_id;
    }
    Ok(resource_id)
}

// pluginSettings - the settings of the plugin from the config and the environment; None if no plugin URL is set.
fn plugin_settings(kv: &KVS, server_region: &str) -> Result<Option<PluginSettings>> {
    let plugin_url = env::get_value(ENV_IDENTITY_PLUGIN_URL, &kv.get_value(URL));
    if plugin_url == "" {
        return Ok(None);
    }

    let auth_token = env::get_value(ENV_IDENTITY_PLUGIN_AUTH_TOKEN, &kv.get_value(AUTH_TOKEN));

    let url = xnet::parse_httpurl(&plugin_url)?;

    let role_policy = env::get_value(ENV_IDENTITY_PLUGIN_ROLE_POLICY, &kv.get_value(ROLE_POLICY));
    if role_policy == "" {
        return Err(config::errorf("A role policy must be specified for Identity Management Plugin"));
    }

    let resource_id = plugin_resource_id(&plugin_url, &env::get_value(ENV_IDENTITY_PLUGIN_ROLE_ID, &kv.get_value(ROLE_ID)))?;

    // the id is the hash of the URL or a role id that was checked above, so the constructor cannot refuse it
    let role_arn = arn::new_iam_role_arn(&resource_id, server_region).unwrap_or_default();

    Ok(Some(PluginSettings { url, auth_token, role_policy, role_arn }))
}

// LookupConfig lookup AuthNPlugin from config, override with any ENVs.
pub async fn lookup_config(
    kv: &KVS,
    transport: Option<reqwest::Client>,
    close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,
    server_region: &str,
) -> (Args, Result<()>) {
    if let Err(error) = config::check_valid_keys(config::IDENTITY_PLUGIN_SUB_SYS, kv, &DEFAULT_KVS, &[]) {
        return (Args::default(), Err(error));
    }

    let settings = match plugin_settings(kv, server_region) {
        Ok(Some(settings)) => settings,
        Ok(None) => return (Args::default(), Ok(())),
        Err(error) => return (Args::default(), Err(error)),
    };
    let probed = EndpointProbe { url: &settings.url, auth_token: &settings.auth_token, client: transport.as_ref(), response_hook: close_resp_fn.as_ref() }
        .send()
        .await;
    let args = Args {
        url: Some(settings.url),
        auth_token: settings.auth_token,
        transport,
        close_resp_fn,
        role_policy: settings.role_policy,
        role_arn: settings.role_arn,
    };
    (args, probed)
}

// New - initializes Authorization Management Plugin.
pub fn new(shutdown_ctx: CancellationToken, args: Args) -> Option<Arc<AuthNPlugin>> {
    let url = args.url.filter(|url| url.scheme != "" || args.auth_token != "")?;
    let plugin = Arc::new(AuthNPlugin {
        url,
        auth_token: args.auth_token,
        close_resp_fn: args.close_resp_fn,
        role_policy: args.role_policy,
        role_arn: args.role_arn,
        client: args.transport.unwrap_or_default(),
        shutdown_ctx,
        service_metrics: Arc::new(PluginMetrics::new()),
    });
    let plugin_clone = plugin.clone();
    tokio::spawn(async move { plugin_clone.do_periodic_health_check().await });
    Some(plugin)
}

// successOf - the success response of the plugin; its validity duration must be in range.
pub(super) async fn success_of(resp: reqwest::Response) -> Result<AuthNSuccessResponse> {
    let result: AuthNSuccessResponse = resp.json().await?;

    if result.max_validity_seconds < MIN_VALIDITY_DURATION_SECONDS
        || result.max_validity_seconds > MAX_VALIDITY_DURATION_SECONDS
    {
        return Err(anyhow!(
            "Plugin returned an invalid validity duration ({}) - should be between {} and {}",
            result.max_validity_seconds,
            MIN_VALIDITY_DURATION_SECONDS,
            MAX_VALIDITY_DURATION_SECONDS
        ));
    }
    Ok(result)
}
