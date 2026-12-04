use crate::internal::config::identity::openid::jwt::{CloseRespFn, PublicKeys};
use crate::internal::config::identity::openid::providercfg::ProviderCfg;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::{admin_types, arn, config};
use base64::Engine;
use crate::internal::config::identity::openid::provider;
use crate::internal::config::identity::openid::openid::DUMMY_ROLE_ARN;
use crate::internal::config::identity::openid::openid::err_provider::{err_provider_config_not_found, err_single_provider, provider_settings, role_arn_of};

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

/// Config - OpenID Config
#[derive(Default)]
pub struct Config {
    pub enabled: bool,

    // map of roleARN to providerCfg's
    pub arn_provider_cfgs_map: HashMap<arn::ARN, Arc<ProviderCfg>>,

    // map of config names to providerCfg's
    pub provider_cfgs: HashMap<String, Arc<ProviderCfg>>,

    pub pub_keys: PublicKeys,
    pub role_arn_policy_map: HashMap<arn::ARN, String>,

    pub transport: reqwest::Client,
    pub close_resp_fn: Option<CloseRespFn>,
}

impl Config {
/// Clone returns a cloned copy of OpenID config.
    pub fn duplicate(&self) -> Config {
        // Go: if r == nil { return Config{} }
        let mut cfg = Config {
            enabled: self.enabled,
            arn_provider_cfgs_map: HashMap::with_capacity(self.arn_provider_cfgs_map.len()),
            provider_cfgs: HashMap::with_capacity(self.provider_cfgs.len()),
            pub_keys: self.pub_keys.clone(),
            role_arn_policy_map: HashMap::with_capacity(self.role_arn_policy_map.len()),
            transport: self.transport.clone(),
            close_resp_fn: self.close_resp_fn.clone(),
        };
        cfg.arn_provider_cfgs_map.extend(self.arn_provider_cfgs_map.iter().map(|(k, value)| (k.clone(), value.clone())));
        cfg.provider_cfgs.extend(self.provider_cfgs.iter().map(|(k, value)| (k.clone(), value.clone())));
        cfg.role_arn_policy_map.extend(self.role_arn_policy_map.iter().map(|(k, value)| (k.clone(), value.clone())));
        cfg
    }
}

impl Config {
// withoutProviders - a config with no providers (yet).
    pub(super) fn without_providers(transport: reqwest::Client, close_resp_fn: Option<CloseRespFn>) -> Config {
        Config {
            enabled: false,
            arn_provider_cfgs_map: HashMap::new(),
            provider_cfgs: HashMap::new(),
            pub_keys: PublicKeys::default(),
            role_arn_policy_map: HashMap::new(),
            transport,
            close_resp_fn,
        }
    }

// assignRole - a provider with a role policy gets a role ARN, one without must have a claim name.
    pub(super) fn assign_role(&mut self, provider: &mut ProviderCfg, server_region: &str) -> Result<()> {
        if provider.role_policy != "" {
            provider.role_arn = role_arn_of(provider, server_region)?;
            self.role_arn_policy_map.insert(provider.role_arn.clone(), provider.role_policy.clone());
        } else if provider.claim_name == "" {
            return Err(config::errorf("A role policy or claim name must be specified".to_string()));
        }
        Ok(())
    }

// addProvider - registers the provider under its role ARN (the dummy one without a role policy) and its target
    // name; returns the ARN.
    pub(super) fn add_provider(&mut self, cfg_name: &str, provider: ProviderCfg) -> Result<arn::ARN> {
        let mut arn_key = provider.role_arn.clone();
        if provider.role_policy == "" {
            arn_key = DUMMY_ROLE_ARN.clone();
            // Ensure that at most one JWT policy claim based provider may be
            // defined.
            if self.arn_provider_cfgs_map.contains_key(&*DUMMY_ROLE_ARN) {
                return Err(err_single_provider());
            }
        }

        let provider = Arc::new(provider);
        self.arn_provider_cfgs_map.insert(arn_key.clone(), provider.clone());
        self.provider_cfgs.insert(cfg_name.to_string(), provider);
        Ok(arn_key)
    }
}

impl Config {
// reportedValue - the value reported for a config parameter; None for a default value that is not reported (but
    // for the enable key, which is set from the live configuration if one is present).
    fn reported_value(&self, cfg_name: &str, key: &str, is_default: bool, value: &str) -> Option<String> {
        if !is_default {
            return Some(value.to_string());
        }
        if key != admin_types::ENABLE_KEY || !self.provider_cfgs.contains_key(cfg_name) {
            return None;
        }
        Some(if self.enabled { "on" } else { "off" }.to_string())
    }

// roleARNInfo - the role ARN of the provider of a target that has a role policy.
    fn role_arn_info(&self, cfg_name: &str) -> Option<admin_types::IDPCfgInfo> {
        let prov_cfg = self.provider_cfgs.get(cfg_name).filter(|provider| provider.role_policy != "")?;
        Some(admin_types::IDPCfgInfo {
            key: "roleARN".to_string(),
            value: prov_cfg.role_arn.string(),
            is_cfg: false,
            ..Default::default()
        })
    }

/// GetConfigInfo - returns configuration and related info for the given IDP
    /// provider.
    pub fn get_config_info(&self, server_config: &config::Config, cfg_name: &str) -> Result<Vec<admin_types::IDPCfgInfo>> {
        let open_id_configs = server_config.get_available_targets(config::IDENTITY_OPEN_ID_SUB_SYS)?;

        let present = open_id_configs.iter().any(|name| name == cfg_name);

        if !present {
            return Err(err_provider_config_not_found());
        }

        // the targets above exist only for a sub-system with defaults, which is all the resolution needs
        let kvsrcs = server_config.get_resolved_config_params(config::IDENTITY_OPEN_ID_SUB_SYS, cfg_name, true).unwrap_or_default();

        let mut res: Vec<admin_types::IDPCfgInfo> = Vec::with_capacity(kvsrcs.len() + 1);
        for kvsrc in kvsrcs {
            // skip returning default config values.
            let Some(value) = self.reported_value(cfg_name, &kvsrc.key, kvsrc.src == config::VALUE_SOURCE_DEF, &kvsrc.value) else {
                continue;
            };
            res.push(admin_types::IDPCfgInfo {
                key: kvsrc.key.clone(),
                value: value,
                is_cfg: true,
                is_env: kvsrc.src == config::VALUE_SOURCE_ENV,
                ..Default::default()
            });
        }

        // Append roleARN
        res.extend(self.role_arn_info(cfg_name));

        // sort the structs by the key
        res.sort_by(|left, right| left.key.cmp(&right.key));

        Ok(res)
    }

// listItem - the entry of a target in the list of configurations.
    fn list_item(&self, config: &str) -> admin_types::IDPListItem {
        let Some(pcfg) = self.provider_cfgs.get(config) else {
            return admin_types::IDPListItem {
                type_: "openid".to_string(),
                name: config.to_string(),
                enabled: false,
                ..Default::default()
            };
        };
        let mut role_arn = String::new();
        if pcfg.role_policy != "" {
            role_arn = pcfg.role_arn.string();
        }
        admin_types::IDPListItem {
            type_: "openid".to_string(),
            name: config.to_string(),
            enabled: self.enabled,
            role_arn: role_arn,
            ..Default::default()
        }
    }

/// GetConfigList - list openID configurations
    pub fn get_config_list(&self, server_config: &config::Config) -> Result<Vec<admin_types::IDPListItem>> {
        let open_id_configs = server_config.get_available_targets(config::IDENTITY_OPEN_ID_SUB_SYS)?;
        Ok(open_id_configs.iter().map(|cfg| self.list_item(cfg)).collect())
    }
}

impl Config {
/// GetSettings - fetches OIDC settings for site-replication related validation.
    /// NOTE that region must be populated by caller as this package does not know.
    pub fn get_settings(&self) -> admin_types::OpenIDSettings {
        let mut res = admin_types::OpenIDSettings::default();
        if !self.enabled {
            return res;
        }
        // lookup_config marks every loaded configuration enabled, also one without a provider: the settings say what the
        // type documents, that there is at least one OpenID IDP configuration.
        res.enabled = !self.arn_provider_cfgs_map.is_empty();
        // h := sha256.New()  (internal/hash/sha256 -> sha2::Sha256)
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        for (arn, prov_cfg) in &self.arn_provider_cfgs_map {
            hasher.update(prov_cfg.client_secret.as_bytes());
            let hashed_secret = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize_reset());
            let settings = provider_settings(prov_cfg, hashed_secret);
            if *arn != *DUMMY_ROLE_ARN {
                res.roles.get_or_insert_with(HashMap::new).insert(arn.string(), settings);
            } else {
                res.claim_provider = settings;
            }
        }

        res
    }

/// GetIAMPolicyClaimName - returns the policy claim name for the (at most one)
    /// provider configured without a role policy.
    pub fn get_iam_policy_claim_name(&self) -> String {
        let Some(p_cfg) = self.arn_provider_cfgs_map.get(&*DUMMY_ROLE_ARN) else {
            return String::new();
        };
        format!("{}{}", p_cfg.claim_prefix, p_cfg.claim_name)
    }

/// LookupUser lookup userid for the provider
    pub async fn lookup_user(&self, role_arn: &str, userid: &str) -> Result<provider::User> {
        // Can safely ignore error here as empty or invalid ARNs will not be
        // mapped.
        let arn_val = arn::parse_text(role_arn).unwrap_or_default();
        // A role without a vendor provider has no user directory to ask (Go would call a nil interface).
        let Some((p_cfg, prov)) = self.arn_provider_cfgs_map.get(&arn_val).and_then(|provider_cfg| provider_cfg.provider.as_ref().map(|provider| (provider_cfg, provider))) else {
            // Without any specific logic for a provider, all accounts
            // are always enabled.
            return Ok(provider::User { id: userid.to_string(), enabled: true, ..Default::default() });
        };
        match prov.lookup_user(userid).await {
            Ok(user) => return Ok(user),
            Err(error) if !provider::is_err_access_token_expired(&error) => return Err(error),
            Err(_) => {}
        }
        // err == provider.ErrAccessTokenExpired
        prov.login_with_client_id(&p_cfg.client_id, &p_cfg.client_secret).await?;
        prov.lookup_user(userid).await
    }

/// ProviderEnabled returns true if any vendor specific provider is enabled.
    pub fn provider_enabled(&self) -> bool {
        if !self.enabled {
            return false;
        }
        for (_, provider_cfg) in &self.arn_provider_cfgs_map {
            if provider_cfg.provider.is_some() {
                return true;
            }
        }
        false
    }

/// GetRoleInfo - returns ARN to policies map if a role policy based openID
    /// provider is configured. Otherwise returns nil.
    pub fn get_role_info(&self) -> Option<&HashMap<arn::ARN, String>> {
        for (_, provider_cfg) in &self.arn_provider_cfgs_map {
            if provider_cfg.role_policy != "" {
                return Some(&self.role_arn_policy_map);
            }
        }
        None
    }
}

impl Config {
/// GetUserReadableClaim returns the human readable claim name for the given
    /// configuration name.
    pub fn get_user_readable_claim(&self, cfg_name: &str) -> String {
        self.provider_cfgs.get(cfg_name).map_or_else(String::new, |p_cfg| p_cfg.user_readable_claim.clone())
    }

/// GetUserIDClaim returns the user ID claim for the given configuration name, or "sub" if not set.
    pub fn get_user_id_claim(&self, cfg_name: &str) -> String {
        match self.provider_cfgs.get(cfg_name) {
            Some(p_cfg) => {
                if p_cfg.user_id_claim != "" {
                    return p_cfg.user_id_claim.clone();
                }
                "sub".to_string()
            }
            None => String::new(), // an incorrect config should be handled outside this function
        }
    }
}
