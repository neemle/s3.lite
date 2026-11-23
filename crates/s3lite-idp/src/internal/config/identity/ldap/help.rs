//! PORT OF go-src/internal/config/identity/ldap/help.go (118 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::ldap::config::{
    DEFAULT_KVS, GROUP_SEARCH_BASE_DN, GROUP_SEARCH_FILTER, LOOKUP_BIND_DN, LOOKUP_BIND_PASSWORD,
    SERVER_ADDR, SERVER_INSECURE, SERVER_START_TLS, SRV_RECORD_NAME, STS_TRUSTED_PROXIES,
    TLS_SKIP_VERIFY, USER_DN_ATTRIBUTES, USER_DN_SEARCH_BASE_DN, USER_DN_SEARCH_FILTER,
};
use crate::internal::config;

// Help template for LDAP identity feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: SERVER_ADDR.to_string(),
            description: format!("{}{}", r#"AD/LDAP server address e.g. "myldap.com" or "myldapserver.com:636""#, default_help_postfix(SERVER_ADDR)),
            type_: "address".to_string(),
            sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            key: SRV_RECORD_NAME.to_string(),
            description: format!("{}{}", r#"DNS SRV record name for LDAP service, if given, must be one of "ldap", "ldaps" or "on""#, default_help_postfix(SRV_RECORD_NAME)),
            optional: true,
            type_: "string".to_string(),
            sensitive: false,
            ..Default::default()
        },
        config::HelpKV {
            key: LOOKUP_BIND_DN.to_string(),
            description: format!("{}{}", "DN for LDAP read-only service account used to perform DN and group lookups", default_help_postfix(LOOKUP_BIND_DN)),
            optional: true,
            type_: "string".to_string(),
            sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            key: LOOKUP_BIND_PASSWORD.to_string(),
            description: format!("{}{}", "Password for LDAP read-only service account used to perform DN and group lookups", default_help_postfix(LOOKUP_BIND_PASSWORD)),
            optional: true,
            type_: "string".to_string(),
            sensitive: true,
            secret: true,
            ..Default::default()
        },
        config::HelpKV {
            key: USER_DN_SEARCH_BASE_DN.to_string(),
            description: format!("{}{}", r#"";" separated list of user search base DNs e.g. "dc=myldapserver,dc=com""#, default_help_postfix(USER_DN_SEARCH_BASE_DN)),
            optional: true,
            type_: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: USER_DN_SEARCH_FILTER.to_string(),
            description: format!("{}{}", "Search filter to lookup user DN", default_help_postfix(USER_DN_SEARCH_FILTER)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: USER_DN_ATTRIBUTES.to_string(),
            description: format!("{}{}", r#""," separated list of user DN attributes e.g. "uid,cn,mail,sshPublicKey""#, default_help_postfix(USER_DN_ATTRIBUTES)),
            optional: true,
            type_: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: GROUP_SEARCH_FILTER.to_string(),
            description: format!("{}{}", r#"search filter for groups e.g. "(&(objectclass=groupOfNames)(memberUid=%s))""#, default_help_postfix(GROUP_SEARCH_FILTER)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: GROUP_SEARCH_BASE_DN.to_string(),
            description: format!("{}{}", r#"";" separated list of group search base DNs e.g. "dc=myldapserver,dc=com""#, default_help_postfix(GROUP_SEARCH_BASE_DN)),
            optional: true,
            type_: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: TLS_SKIP_VERIFY.to_string(),
            description: format!("{}{}", "trust server TLS without verification", default_help_postfix(TLS_SKIP_VERIFY)),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: SERVER_INSECURE.to_string(),
            description: format!("{}{}", "allow plain text connection to AD/LDAP server", default_help_postfix(SERVER_INSECURE)),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: SERVER_START_TLS.to_string(),
            description: format!("{}{}", "use StartTLS connection to AD/LDAP server", default_help_postfix(SERVER_START_TLS)),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: STS_TRUSTED_PROXIES.to_string(),
            description: format!("{}{}", "comma/semicolon/whitespace-separated list of trusted proxy IPs or CIDRs whose forwarded client IP headers may be used for LDAP STS rate limiting", default_help_postfix(STS_TRUSTED_PROXIES)),
            optional: true,
            type_: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: config::COMMENT.to_string(),
            description: config::DEFAULT_COMMENT.to_string(),
            optional: true,
            type_: "sentence".to_string(),
            ..Default::default()
        },
    ])
});
