//! PORT OF go-src/internal/config/identity/ldap/config.go (363 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::internal::pkg::ldap;
use crate::internal::admin_types;

pub const defaultLDAPExpiry: Duration = Duration::from_secs(3600);

pub const minLDAPExpiry: Duration = Duration::from_secs(15 * 60);
pub const maxLDAPExpiry: Duration = Duration::from_secs(365 * 24 * 3600);

/// Config contains AD/LDAP server connectivity information.
#[derive(Clone, Default)]
pub struct Config {
    pub LDAP: ldap::Config,

    pub stsExpiryDuration: Duration, // contains converted value
    pub stsTrustedProxies: config::TrustedProxies,
}

impl Config {
    /// Enabled returns if LDAP is enabled.
    pub fn Enabled(&self) -> bool {
        self.LDAP.Enabled
    }

    /// Clone returns a cloned copy of LDAP config.
    pub fn Clone(&self) -> Config {
        // Go: if l == nil { return Config{} }
        
        Config {
            LDAP: self.LDAP.Clone(),
            stsExpiryDuration: self.stsExpiryDuration,
            stsTrustedProxies: self.stsTrustedProxies.clone(),
        }
    }
}

// LDAP keys and envs.
pub const ServerAddr: &str = "server_addr";
pub const SRVRecordName: &str = "srv_record_name";
pub const LookupBindDN: &str = "lookup_bind_dn";
pub const LookupBindPassword: &str = "lookup_bind_password";
pub const UserDNSearchBaseDN: &str = "user_dn_search_base_dn";
pub const UserDNSearchFilter: &str = "user_dn_search_filter";
pub const UserDNAttributes: &str = "user_dn_attributes";
pub const GroupSearchFilter: &str = "group_search_filter";
pub const GroupSearchBaseDN: &str = "group_search_base_dn";
pub const TLSSkipVerify: &str = "tls_skip_verify";
pub const ServerInsecure: &str = "server_insecure";
pub const ServerStartTLS: &str = "server_starttls";
pub const STSTrustedProxies: &str = "sts_trusted_proxies";

pub const EnvServerAddr: &str = "S3LITE_IDENTITY_LDAP_SERVER_ADDR";
pub const EnvSRVRecordName: &str = "S3LITE_IDENTITY_LDAP_SRV_RECORD_NAME";
pub const EnvTLSSkipVerify: &str = "S3LITE_IDENTITY_LDAP_TLS_SKIP_VERIFY";
pub const EnvServerInsecure: &str = "S3LITE_IDENTITY_LDAP_SERVER_INSECURE";
pub const EnvServerStartTLS: &str = "S3LITE_IDENTITY_LDAP_SERVER_STARTTLS";
pub const EnvUsernameFormat: &str = "S3LITE_IDENTITY_LDAP_USERNAME_FORMAT";
pub const EnvUserDNSearchBaseDN: &str = "S3LITE_IDENTITY_LDAP_USER_DN_SEARCH_BASE_DN";
pub const EnvUserDNSearchFilter: &str = "S3LITE_IDENTITY_LDAP_USER_DN_SEARCH_FILTER";
pub const EnvUserDNAttributes: &str = "S3LITE_IDENTITY_LDAP_USER_DN_ATTRIBUTES";
pub const EnvGroupSearchFilter: &str = "S3LITE_IDENTITY_LDAP_GROUP_SEARCH_FILTER";
pub const EnvGroupSearchBaseDN: &str = "S3LITE_IDENTITY_LDAP_GROUP_SEARCH_BASE_DN";
pub const EnvLookupBindDN: &str = "S3LITE_IDENTITY_LDAP_LOOKUP_BIND_DN";
pub const EnvLookupBindPassword: &str = "S3LITE_IDENTITY_LDAP_LOOKUP_BIND_PASSWORD";
pub const EnvSTSTrustedProxies: &str = "S3LITE_IDENTITY_LDAP_STS_TRUSTED_PROXIES";

pub static removedKeys: &[&str] = &[
    "sts_expiry",
    "username_format",
    "username_search_filter",
    "username_search_base_dn",
    "group_name_attribute",
];

// DefaultKVS - default config for LDAP config
pub static DefaultKVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV { Key: config::Enable.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: ServerAddr.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: SRVRecordName.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: UserDNSearchBaseDN.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: UserDNSearchFilter.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: UserDNAttributes.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: GroupSearchFilter.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: GroupSearchBaseDN.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: TLSSkipVerify.to_string(), Value: config::EnableOff.to_string(), ..Default::default() },
        config::KV { Key: ServerInsecure.to_string(), Value: config::EnableOff.to_string(), ..Default::default() },
        config::KV { Key: ServerStartTLS.to_string(), Value: config::EnableOff.to_string(), ..Default::default() },
        config::KV { Key: LookupBindDN.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: LookupBindPassword.to_string(), Value: String::new(), ..Default::default() },
        config::KV { Key: STSTrustedProxies.to_string(), Value: String::new(), ..Default::default() },
    ])
});

impl Config {
    /// SetSTSTrustedProxies parses and stores the LDAP STS trusted proxy allowlist.
    pub fn SetSTSTrustedProxies(&mut self, value: &str) -> Result<()> {
        let prefixes = config::ParseTrustedProxies(value, "LDAP STS trusted proxy")?;
        self.stsTrustedProxies = prefixes;
        Ok(())
    }

    /// IsSTSTrustedProxy reports whether the peer IP is allowed to supply forwarded headers
    /// for LDAP STS source bucketing. This allowlist covers STS login rate-limit
    /// bucketing only; the allowlist governing aws:SourceIp and the audit client
    /// address lives in internal/handlers.
    pub fn IsSTSTrustedProxy(&self, peerIP: &str) -> bool {
        // Go: if l == nil { return false }
        self.stsTrustedProxies.Contains(peerIP)
    }
}

/// Enabled returns if LDAP config is enabled.
pub fn Enabled(kvs: &config::KVS) -> bool {
    kvs.Get(ServerAddr) != ""
}

// purgeRemovedKeys - deletes the keys that are not supported anymore from the default target.
fn purgeRemovedKeys(s: &mut config::Config) {
    let mut kvs = s.kv(config::IdentityLDAPSubSys, config::Default).clone();
    if kvs.len() > 0 {
        for k in removedKeys {
            kvs.Delete(k);
        }
        s.get_mut(config::IdentityLDAPSubSys).unwrap().insert(config::Default.to_string(), kvs);
    }
}

// connectionConfig - the LDAP connection config of a server address (the TLS settings are completed by the caller).
fn connectionConfig(ldapServer: String, srvRecordName: String, rootCAs: Option<Arc<rustls::RootCertStore>>) -> ldap::Config {
    // Set ServerName in TLS config for proper certificate validation
    let host = match crate::pkg::net::SplitHostPort(&ldapServer) {
        Ok((h, _)) => h,
        Err(_) => ldapServer.clone(),
    };

    ldap::Config {
        ServerAddr: ldapServer,
        SRVRecordName: srvRecordName,
        TLS: Some(ldap::TlsConfig {
            ServerName: host,
            // TODO(port): MinVersion TLS1.2, NextProtos h2/http1.1, ClientSessionCache LRU(100)
            MinVersion: 0x0303,
            NextProtos: vec!["h2".to_string(), "http/1.1".to_string()],
            ClientSessionCache: 100,
            CipherSuites: s3lite_tlskit::TLSCiphersBackwardCompatible(), // Contains RSA key exchange
            RootCAs: rootCAs,
            InsecureSkipVerify: false,
        }),
        ..Default::default()
    }
}

// setBoolOpt - sets the flag from the value of a config parameter, if one is given.
fn setBoolOpt(v: &str, flag: &mut bool) -> Result<()> {
    if v != "" {
        *flag = config::ParseBool(v)?;
    }
    Ok(())
}

// applySettings - fills the config from the values of the config parameters; returns whether the enable flag was
// explicitly set.
fn applySettings(l: &mut Config, getCfgVal: &dyn Fn(&str) -> String) -> Result<bool> {
    // Parse explicitly set enable=on/off flag.
    let v = getCfgVal(config::Enable);
    setBoolOpt(&v, &mut l.LDAP.Enabled)?;

    l.stsExpiryDuration = defaultLDAPExpiry;

    // LDAP connection configuration
    setBoolOpt(&getCfgVal(ServerInsecure), &mut l.LDAP.ServerInsecure)?;
    setBoolOpt(&getCfgVal(ServerStartTLS), &mut l.LDAP.ServerStartTLS)?;
    setBoolOpt(&getCfgVal(TLSSkipVerify), &mut l.LDAP.TLS.as_mut().unwrap().InsecureSkipVerify)?;

    // Lookup bind user configuration
    l.LDAP.LookupBindDN = getCfgVal(LookupBindDN);
    l.LDAP.LookupBindPassword = getCfgVal(LookupBindPassword);

    // User DN search configuration
    l.LDAP.UserDNSearchFilter = getCfgVal(UserDNSearchFilter);
    l.LDAP.UserDNSearchBaseDistName = getCfgVal(UserDNSearchBaseDN);
    l.LDAP.UserDNAttributes = getCfgVal(UserDNAttributes);

    // Group search params configuration
    l.LDAP.GroupSearchFilter = getCfgVal(GroupSearchFilter);
    l.LDAP.GroupSearchBaseDistName = getCfgVal(GroupSearchBaseDN);
    l.SetSTSTrustedProxies(&getCfgVal(STSTrustedProxies))?;
    Ok(v != "")
}

/// Lookup - initializes LDAP config, overrides config, if any ENV values are set.
pub fn Lookup(s: &mut config::Config, rootCAs: Option<Arc<rustls::RootCertStore>>) -> (Config, Option<Error>) {
    let mut l = Config::default();

    // Purge all removed keys first
    purgeRemovedKeys(s);

    if let Err(err) = s.CheckValidKeys(config::IdentityLDAPSubSys, &removedKeys.iter().map(std::string::ToString::to_string).collect::<Vec<String>>()) {
        return (l, Some(err));
    }

    let getCfgVal = |cfgParam: &str| -> String {
        // As parameters are already validated, we skip checking
        // if the config param was found.
        let (val, _, _) = s.ResolveConfigParam(config::IdentityLDAPSubSys, config::Default, cfgParam, false);
        val
    };

    let ldapServer = getCfgVal(ServerAddr);
    if ldapServer == "" {
        return (l, None);
    }
    l.LDAP = connectionConfig(ldapServer, getCfgVal(SRVRecordName), rootCAs);

    let isEnableFlagExplicitlySet = match applySettings(&mut l, &getCfgVal) {
        Ok(explicit) => explicit,
        Err(err) => return (l, Some(err)),
    };

    // If enable flag was not explicitly set, we treat it as implicitly set at
    // this point as necessary configuration is available.
    if !isEnableFlagExplicitlySet && !l.LDAP.Enabled {
        l.LDAP.Enabled = true;
    }
    // Validate and test configuration.
    let valResult = l.LDAP.Validate();
    if !valResult.IsOk() {
        // Set to false if configuration fails to validate.
        l.LDAP.Enabled = false;
        return (l, Some(anyhow::Error::new(valResult)));
    }

    (l, None)
}

impl Config {
    /// GetConfigList - returns a list of LDAP configurations.
    pub fn GetConfigList(&self, s: &config::Config) -> Result<Vec<admin_types::IDPListItem>> {
        let ldapConfigs = s.GetAvailableTargets(config::IdentityLDAPSubSys)?;

        // For now, ldapConfigs will only have a single entry for the default
        // configuration.

        let mut res: Vec<admin_types::IDPListItem> = Vec::new();
        for cfg in ldapConfigs {
            res.push(admin_types::IDPListItem {
                Type: "ldap".to_string(),
                Name: cfg,
                Enabled: self.Enabled(),
                ..Default::default()
            });
        }

        Ok(res)
    }
}

/// ErrProviderConfigNotFound - represents a non-existing provider error.
pub fn ErrProviderConfigNotFound() -> Error {
    Error::new(crate::internal::config::identity::ProviderConfigNotFound)
}

impl Config {
    /// GetConfigInfo - returns config details for an LDAP configuration.
    pub fn GetConfigInfo(&self, s: &config::Config, cfgName: &str) -> Result<Vec<admin_types::IDPCfgInfo>> {
        // For now only a single LDAP config is supported.
        if cfgName != admin_types::Default {
            return Err(ErrProviderConfigNotFound());
        }
        let kvsrcs = s.GetResolvedConfigParams(config::IdentityLDAPSubSys, cfgName, true)?;

        let mut res: Vec<admin_types::IDPCfgInfo> = Vec::with_capacity(kvsrcs.len());
        for kvsrc in kvsrcs {
            // skip default values.
            if kvsrc.Src == config::ValueSourceDef {
                continue;
            }
            res.push(admin_types::IDPCfgInfo {
                Key: kvsrc.Key.clone(),
                Value: kvsrc.Value.clone(),
                IsCfg: true,
                IsEnv: kvsrc.Src == config::ValueSourceEnv,
                ..Default::default()
            });
        }

        // sort the structs by the key
        res.sort_by(|a, b| a.Key.cmp(&b.Key));

        Ok(res)
    }
}
