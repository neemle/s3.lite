use crate::internal::pkg::net as xnet;
use crate::internal::config::identity::openid::jwt::{CloseRespFn, PublicKeys, parse_discovery_doc};
use crate::internal::config::identity::openid::providercfg::{ProviderCfg, new_provider_cfg_from_config};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::{admin_types, arn, auth, config};
use crate::s3_client::pkg::set;
use crate::internal::pkg::{env, policy};
use base64::Engine;
use sha1::Digest;
use std::time::Duration;
use crate::internal::config::identity::openid::provider;
use crate::internal::config::identity::openid::openid::constants::{CONFIG_URL, JWKS_URL, SCOPES};
use crate::internal::config::identity::openid::openid::config::Config;

pub(crate) fn err_single_provider() -> Error {
    config::errorf("Only one OpenID provider can be configured if not using role policy mapping".to_string())
}

/// removeDeprecatedKeys - deletes the keys that are not supported anymore from all targets.
fn remove_deprecated_keys(server_config: &mut config::Config, deprecated_keys: &[String]) {
    // remove this since we have removed support for this already.
    for kvs in server_config.get_mut(config::IDENTITY_OPEN_ID_SUB_SYS).into_iter().flat_map(HashMap::values_mut) {
        for deprecated_key in deprecated_keys {
            kvs.delete(deprecated_key);
        }
    }
}

// newEnabledProvider - the provider config of a target and its config URL; None if the target is not enabled.
fn new_enabled_provider(get_cfg_val: &dyn Fn(&str) -> String) -> Result<Option<(ProviderCfg, String)>> {
    // In the past, when only one openID provider was allowed, there
    // was no `enable` parameter - the configuration is turned off
    // by clearing the values. With multiple providers, we support
    // individually enabling/disabling provider configurations. If
    // the enable parameter's value is non-empty, we use that
    // setting, otherwise we treat it as enabled if some important
    // parameters are non-empty.
    let cfg_enable_val = get_cfg_val(config::ENABLE);
    let is_explicitly_enabled = cfg_enable_val != "";

    // No need to continue loading if the config is not enabled.
    if is_explicitly_enabled && !config::parse_bool(&cfg_enable_val)? {
        return Ok(None);
    }

    let provider = new_provider_cfg_from_config(get_cfg_val);
    let config_url = get_cfg_val(CONFIG_URL);
    if !is_explicitly_enabled && provider.client_id == "" && provider.client_secret == "" && config_url == "" {
        return Ok(None);
    }
    Ok(Some((provider, config_url)))
}

// checkScopes - the customized scopes are a comma separated list without empty entries.
fn check_scopes(scope_list: &str) -> Result<()> {
    if scope_list.split(',').any(|scope| scope.trim() == "") {
        return Err(config::errorf(format!("empty scope value is not allowed '{}', please refer to our documentation", scope_list)));
    }
    Ok(())
}

// checkClaimNameWithRolePolicy - the claim name is the default one if a role policy is set.
fn check_claim_name_with_role_policy(provider: &ProviderCfg) -> Result<()> {
    // Check if claim name is the non-default value and role policy is set.
    if provider.claim_name != policy::POLICY_NAME && provider.role_policy != "" {
        // In the unlikely event that the user specifies
        // `policy.PolicyName` as the claim name explicitly and sets
        // a role policy, this check is thwarted, but we will be using
        // the role policy anyway.
        return Err(config::errorf(format!("Role Policy (=`{}`) and Claim Name (=`{}`) cannot both be set", provider.role_policy, provider.claim_name)));
    }
    Ok(())
}

// loadDiscovery - fetches the discovery document of the provider and validates what it says.
async fn load_discovery(
    provider: &mut ProviderCfg,
    config_url: &str,
    scope_list: &str,
    transport: &reqwest::Client,
    close_resp_fn: Option<&CloseRespFn>,
) -> Result<()> {
    let config_url = xnet::parse_httpurl(config_url)?;
    provider.discovery_doc = parse_discovery_doc(&config_url, transport, close_resp_fn).await?;

    if scope_list != "" {
        // Client customized scopes replace the discovery document scopes.
        check_scopes(scope_list)?;
    }

    check_claim_name_with_role_policy(provider)?;

    let jwks_url = provider.discovery_doc.jwks_uri.clone();
    if jwks_url == "" {
        return Err(config::errorf(format!("no JWKS URI found in your provider's discovery doc (config_url={})", config_url)));
    }

    provider.jwks_url = xnet::parse_httpurl(&jwks_url)?;
    Ok(())
}

// roleARNOf - the role ARN of a provider with a role policy: a hash of the client ID.
pub(super) fn role_arn_of(provider: &ProviderCfg, server_region: &str) -> Result<arn::ARN> {
    // RolePolicy is validated by IAM System during its
    // initialization.
    if provider.client_id == "" {
        return Err(config::errorf("client ID must not be empty".to_string()));
    }

    // We set the resource ID of the role arn as a hash of client
    // ID, so we can get a short roleARN that stays the same on
    // restart.
    let mut hasher = sha1::Sha1::new();
    hasher.update(provider.client_id.as_bytes());
    let resource_id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize());
    // a base64url id always is a valid resource id, so the constructor cannot refuse it
    Ok(arn::new_iam_role_arn(&resource_id, server_region).unwrap_or_default())
}

/// LookupConfig lookup jwks from config, override with any ENVs.
pub async fn lookup_config(server_config: &mut config::Config, transport: Option<reqwest::Client>, close_resp_fn: Option<CloseRespFn>, server_region: &str) -> Result<Config> {
    let transport = transport.unwrap_or_default(); // None: http.DefaultTransport
    let mut config = Config::without_providers(transport.clone(), close_resp_fn.clone());

    let mut seen_client_i_ds = set::new_string_set();

    let deprecated_keys = vec![JWKS_URL.to_string()];
    remove_deprecated_keys(server_config, &deprecated_keys);
    server_config.check_valid_keys(config::IDENTITY_OPEN_ID_SUB_SYS, &deprecated_keys)?;

    // the key check above fails already when the sub-system has no defaults, the only reason to have no targets
    let open_id_targets = server_config.get_available_targets(config::IDENTITY_OPEN_ID_SUB_SYS).unwrap_or_default();

    for cfg_name in &open_id_targets {
        let get_cfg_val = |cfg_param: &str| -> String {
            // As parameters are already validated, we skip checking
            // if the config param was found.
            let (value, _, _) = server_config.resolve_config_param(config::IDENTITY_OPEN_ID_SUB_SYS, cfg_name, cfg_param, false);
            value
        };
        let Some((mut provider, config_url)) = new_enabled_provider(&get_cfg_val)? else {
            continue;
        };

        // Validate that client ID has not been duplicately specified.
        if seen_client_i_ds.includes(&provider.client_id) {
            return Err(config::errorf(format!("Client ID {} is present with multiple OpenID configurations", provider.client_id)));
        }
        seen_client_i_ds.add_entry(&provider.client_id);

        load_discovery(&mut provider, &config_url, &get_cfg_val(SCOPES), &transport, close_resp_fn.as_ref()).await?;

        config.assign_role(&mut provider, server_region)?;
        provider.initialize_provider(&get_cfg_val, &config.transport)?;
        let arn_key = config.add_provider(cfg_name, provider)?;
        config.populate_public_key(arn_key).await?;
    }

    config.enabled = true;

    Ok(config)
}

/// ErrProviderConfigNotFound - represents a non-existing provider error.
pub(crate) fn err_provider_config_not_found() -> Error {
    Error::new(crate::internal::config::identity::ProviderConfigNotFound)
}

/// Enabled returns if configURL is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    kvs.get_value(CONFIG_URL) != ""
}

// providerSettings - the settings of a provider as reported for site-replication related validation.
pub(super) fn provider_settings(prov_cfg: &ProviderCfg, hashed_secret: String) -> admin_types::OpenIDProviderSettings {
    admin_types::OpenIDProviderSettings {
        claim_userinfo_enabled: prov_cfg.claim_userinfo,
        role_policy: prov_cfg.role_policy.clone(),
        client_id: prov_cfg.client_id.clone(),
        hashed_client_secret: hashed_secret,
        ..Default::default()
    }
}

/// GetDefaultExpiration - returns the expiration seconds expected.
pub fn get_default_expiration(dsecs: &str) -> Result<Duration> {
    let timeout = env::get_value(config::ENV_SRV_STS_DURATION, "");
    // a negative duration is below MinExpiration like zero, the range check below rejects both
    // an unparsable value falls back to time.Hour
    let mut default_expiry_duration = s3lite_time::parse_signed_duration(&timeout)
        .map_or_else(|_| Duration::from_secs(3600), s3lite_time::SignedDuration::to_std);
    if timeout == "" && dsecs != "" {
        let expiry_secs: i64 = match dsecs.parse::<i64>() {
            Ok(seconds) => seconds,
            Err(_) => return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry)),
        };

        // The duration, in seconds, of the role session.
        // The value can range from 900 seconds (15 minutes)
        // up to 365 days.
        if expiry_secs < config::MIN_EXPIRATION as i64 || expiry_secs > config::MAX_EXPIRATION as i64 {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry));
        }

        default_expiry_duration = Duration::from_secs(expiry_secs as u64);
    } else if timeout == "" {
        return Ok(Duration::from_secs(3600));
    }

    if default_expiry_duration.as_secs_f64() < config::MIN_EXPIRATION as f64 || default_expiry_duration.as_secs_f64() > config::MAX_EXPIRATION as f64 {
        return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry));
    }

    Ok(default_expiry_duration)
}
