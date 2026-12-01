//! PORT OF go-src/internal/config/identity/ldap/config.go (363 lines)
#![warn(unused_must_use)]
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::config;
use crate::internal::pkg::ldap;
use crate::internal::admin_types;

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

pub(crate) const DEFAULT_LDAP_EXPIRY: Duration = Duration::from_secs(3600);

pub(crate) const MIN_LDAP_EXPIRY: Duration = Duration::from_secs(15 * 60);
pub(crate) const MAX_LDAP_EXPIRY: Duration = Duration::from_secs(365 * 24 * 3600);

/// Config contains AD/LDAP server connectivity information.
#[derive(Clone, Default)]
pub struct Config {
    pub ldap: ldap::Config,

    pub sts_expiry_duration: Duration, // contains converted value
    pub sts_trusted_proxies: config::TrustedProxies,
}

impl Config {
    /// Enabled returns if LDAP is enabled.
    pub fn enabled(&self) -> bool {
        self.ldap.enabled
    }
}

// LDAP keys and envs.
pub(crate) const SERVER_ADDR: &str = "server_addr";
pub(crate) const SRV_RECORD_NAME: &str = "srv_record_name";
pub(crate) const LOOKUP_BIND_DN: &str = "lookup_bind_dn";
pub(crate) const LOOKUP_BIND_PASSWORD: &str = "lookup_bind_password";
pub(crate) const USER_DN_SEARCH_BASE_DN: &str = "user_dn_search_base_dn";
pub(crate) const USER_DN_SEARCH_FILTER: &str = "user_dn_search_filter";
pub(crate) const USER_DN_ATTRIBUTES: &str = "user_dn_attributes";
pub(crate) const GROUP_SEARCH_FILTER: &str = "group_search_filter";
pub(crate) const GROUP_SEARCH_BASE_DN: &str = "group_search_base_dn";
pub(crate) const TLS_SKIP_VERIFY: &str = "tls_skip_verify";
pub(crate) const SERVER_INSECURE: &str = "server_insecure";
pub(crate) const SERVER_START_TLS: &str = "server_starttls";
pub(crate) const STS_TRUSTED_PROXIES: &str = "sts_trusted_proxies";


pub(crate) static REMOVED_KEYS: &[&str] = &[
    "sts_expiry",
    "username_format",
    "username_search_filter",
    "username_search_base_dn",
    "group_name_attribute",
];

// DefaultKVS - default config for LDAP config
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV { key: config::ENABLE.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: SERVER_ADDR.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: SRV_RECORD_NAME.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: USER_DN_SEARCH_BASE_DN.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: USER_DN_SEARCH_FILTER.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: USER_DN_ATTRIBUTES.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: GROUP_SEARCH_FILTER.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: GROUP_SEARCH_BASE_DN.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: TLS_SKIP_VERIFY.to_string(), value: config::ENABLE_OFF.to_string(), ..Default::default() },
        config::KV { key: SERVER_INSECURE.to_string(), value: config::ENABLE_OFF.to_string(), ..Default::default() },
        config::KV { key: SERVER_START_TLS.to_string(), value: config::ENABLE_OFF.to_string(), ..Default::default() },
        config::KV { key: LOOKUP_BIND_DN.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: LOOKUP_BIND_PASSWORD.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: STS_TRUSTED_PROXIES.to_string(), value: String::new(), ..Default::default() },
    ])
});

impl Config {
    /// SetSTSTrustedProxies parses and stores the LDAP STS trusted proxy allowlist.
    pub(crate) fn set_sts_trusted_proxies(&mut self, value: &str) -> Result<()> {
        let prefixes = config::parse_trusted_proxies(value, "LDAP STS trusted proxy")?;
        self.sts_trusted_proxies = prefixes;
        Ok(())
    }

    /// IsSTSTrustedProxy reports whether the peer IP is allowed to supply forwarded headers
    /// for LDAP STS source bucketing. This allowlist covers STS login rate-limit
    /// bucketing only; the allowlist governing aws:SourceIp and the audit client
    /// address lives in internal/handlers.
    pub fn is_sts_trusted_proxy(&self, peer_ip: &str) -> bool {
        // Go: if l == nil { return false }
        self.sts_trusted_proxies.includes(peer_ip)
    }
}

/// Enabled returns if LDAP config is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    kvs.get_value(SERVER_ADDR) != ""
}

// purgeRemovedKeys - deletes the keys that are not supported anymore from the default target.
fn purge_removed_keys(server_config: &mut config::Config) {
    let default_target = server_config.get_mut(config::IDENTITY_LDAP_SUB_SYS).and_then(|targets| targets.get_mut(config::DEFAULT));
    for kvs in default_target.into_iter() {
        for key in REMOVED_KEYS {
            kvs.delete(key);
        }
    }
}

// connectionConfig - the LDAP connection config of a server address (the TLS settings are completed by the caller).
fn connection_config(ldap_server: String, srv_record_name: String, root_c_as: Option<Arc<rustls::RootCertStore>>, insecure_skip_verify: bool) -> ldap::Config {
    // Set ServerName in TLS config for proper certificate validation
    let host = match crate::pkg::net::split_host_and_port(&ldap_server) {
        Ok((host_name, _)) => host_name,
        Err(_) => ldap_server.clone(),
    };

    ldap::Config {
        server_addr: ldap_server,
        srv_record_name: srv_record_name,
        tls: Some(ldap::TlsConfig {
            server_name: host,
            // TODO(port): MinVersion TLS1.2, NextProtos h2/http1.1, ClientSessionCache LRU(100)
            min_version: 0x0303,
            next_protos: vec!["h2".to_string(), "http/1.1".to_string()],
            client_session_cache: 100,
            cipher_suites: s3lite_tlskit::tls_ciphers_backward_compatible(), // Contains RSA key exchange
            root_c_as: root_c_as,
            insecure_skip_verify,
        }),
        ..Default::default()
    }
}

// boolSetting - the value of a boolean config parameter; off if none is given.
fn bool_setting(text: &str) -> Result<bool> {
    if text == "" {
        return Ok(false);
    }
    config::parse_bool(text)
}

// applySettings - fills the config from the values of the config parameters; returns whether the enable flag was
// explicitly set.
fn apply_settings(config: &mut Config, get_cfg_val: &dyn Fn(&str) -> String) -> Result<bool> {
    // Parse explicitly set enable=on/off flag.
    let enabled = get_cfg_val(config::ENABLE);
    config.ldap.enabled = bool_setting(&enabled)?;

    config.sts_expiry_duration = DEFAULT_LDAP_EXPIRY;

    // LDAP connection configuration
    config.ldap.server_insecure = bool_setting(&get_cfg_val(SERVER_INSECURE))?;
    config.ldap.server_start_tls = bool_setting(&get_cfg_val(SERVER_START_TLS))?;

    // Lookup bind user configuration
    config.ldap.lookup_bind_dn = get_cfg_val(LOOKUP_BIND_DN);
    config.ldap.lookup_bind_password = get_cfg_val(LOOKUP_BIND_PASSWORD);

    // User DN search configuration
    config.ldap.user_dn_search_filter = get_cfg_val(USER_DN_SEARCH_FILTER);
    config.ldap.user_dn_search_base_dist_name = get_cfg_val(USER_DN_SEARCH_BASE_DN);
    config.ldap.user_dn_attributes = get_cfg_val(USER_DN_ATTRIBUTES);

    // Group search params configuration
    config.ldap.group_search_filter = get_cfg_val(GROUP_SEARCH_FILTER);
    config.ldap.group_search_base_dist_name = get_cfg_val(GROUP_SEARCH_BASE_DN);
    config.set_sts_trusted_proxies(&get_cfg_val(STS_TRUSTED_PROXIES))?;
    Ok(enabled != "")
}

/// Lookup - initializes LDAP config, overrides config, if any ENV values are set.
pub fn lookup(server_config: &mut config::Config, root_c_as: Option<Arc<rustls::RootCertStore>>) -> (Config, Option<Error>) {
    let mut config = Config::default();

    // Purge all removed keys first
    purge_removed_keys(server_config);

    if let Err(err) = server_config.check_valid_keys(config::IDENTITY_LDAP_SUB_SYS, &REMOVED_KEYS.iter().map(std::string::ToString::to_string).collect::<Vec<String>>()) {
        return (config, Some(err));
    }

    let get_cfg_val = |cfg_param: &str| -> String {
        // As parameters are already validated, we skip checking
        // if the config param was found.
        let (value, _, _) = server_config.resolve_config_param(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT, cfg_param, false);
        value
    };

    let ldap_server = get_cfg_val(SERVER_ADDR);
    if ldap_server == "" {
        return (config, None);
    }
    let insecure_skip_verify = match bool_setting(&get_cfg_val(TLS_SKIP_VERIFY)) {
        Ok(skip_verify) => skip_verify,
        Err(err) => return (config, Some(err)),
    };
    config.ldap = connection_config(ldap_server, get_cfg_val(SRV_RECORD_NAME), root_c_as, insecure_skip_verify);

    let is_enable_flag_explicitly_set = match apply_settings(&mut config, &get_cfg_val) {
        Ok(explicit) => explicit,
        Err(err) => return (config, Some(err)),
    };

    validated(config, is_enable_flag_explicitly_set)
}

/// The settings once they are read: enabled when they are complete (unless the enable flag said otherwise), disabled when they do not validate.
fn validated(mut config: Config, is_enable_flag_explicitly_set: bool) -> (Config, Option<Error>) {
    // If enable flag was not explicitly set, we treat it as implicitly set at
    // this point as necessary configuration is available.
    if !is_enable_flag_explicitly_set {
        config.ldap.enabled = true;
    }
    // Validate and test configuration.
    let val_result = config.ldap.ensure_valid();
    if !val_result.is_ok() {
        // Set to false if configuration fails to validate.
        config.ldap.enabled = false;
        return (config, Some(anyhow::Error::new(val_result)));
    }

    (config, None)
}

impl Config {
    /// GetConfigList - returns a list of LDAP configurations.
    pub fn get_config_list(&self, _server_config: &config::Config) -> Result<Vec<admin_types::IDPListItem>> {
        // LDAP is a single-target sub-system: the default configuration is the only entry.
        Ok(vec![admin_types::IDPListItem {
            type_: "ldap".to_string(),
            name: config::DEFAULT.to_string(),
            enabled: self.enabled(),
            ..Default::default()
        }])
    }
}

/// ErrProviderConfigNotFound - represents a non-existing provider error.
pub(crate) fn err_provider_config_not_found() -> Error {
    Error::new(crate::internal::config::identity::ProviderConfigNotFound)
}

impl Config {
    /// GetConfigInfo - returns config details for an LDAP configuration.
    pub fn get_config_info(&self, server_config: &config::Config, cfg_name: &str) -> Result<Vec<admin_types::IDPCfgInfo>> {
        // For now only a single LDAP config is supported.
        if cfg_name != admin_types::DEFAULT {
            return Err(err_provider_config_not_found());
        }
        let kvsrcs = server_config.get_resolved_config_params(config::IDENTITY_LDAP_SUB_SYS, cfg_name, true)?;

        let mut res: Vec<admin_types::IDPCfgInfo> = Vec::with_capacity(kvsrcs.len());
        for kvsrc in kvsrcs {
            // skip default values.
            if kvsrc.src == config::VALUE_SOURCE_DEF {
                continue;
            }
            res.push(admin_types::IDPCfgInfo {
                key: kvsrc.key.clone(),
                value: kvsrc.value.clone(),
                is_cfg: true,
                is_env: kvsrc.src == config::VALUE_SOURCE_ENV,
                ..Default::default()
            });
        }

        // sort the structs by the key
        res.sort_by(|left, right| left.key.cmp(&right.key));

        Ok(res)
    }
}
