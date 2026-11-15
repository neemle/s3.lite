//! PORT OF go-src/internal/config/identity/ldap/help.go (118 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for LDAP identity feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: ServerAddr.to_string(),
            Description: format!("{}{}", r#"AD/LDAP server address e.g. "myldap.com" or "myldapserver.com:636""#, defaultHelpPostfix(ServerAddr)),
            Type: "address".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: SRVRecordName.to_string(),
            Description: format!("{}{}", r#"DNS SRV record name for LDAP service, if given, must be one of "ldap", "ldaps" or "on""#, defaultHelpPostfix(SRVRecordName)),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: false,
            ..Default::default()
        },
        config::HelpKV {
            Key: LookupBindDN.to_string(),
            Description: format!("{}{}", "DN for LDAP read-only service account used to perform DN and group lookups", defaultHelpPostfix(LookupBindDN)),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: LookupBindPassword.to_string(),
            Description: format!("{}{}", "Password for LDAP read-only service account used to perform DN and group lookups", defaultHelpPostfix(LookupBindPassword)),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            Secret: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: UserDNSearchBaseDN.to_string(),
            Description: format!("{}{}", r#"";" separated list of user search base DNs e.g. "dc=myldapserver,dc=com""#, defaultHelpPostfix(UserDNSearchBaseDN)),
            Optional: true,
            Type: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: UserDNSearchFilter.to_string(),
            Description: format!("{}{}", "Search filter to lookup user DN", defaultHelpPostfix(UserDNSearchFilter)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: UserDNAttributes.to_string(),
            Description: format!("{}{}", r#""," separated list of user DN attributes e.g. "uid,cn,mail,sshPublicKey""#, defaultHelpPostfix(UserDNAttributes)),
            Optional: true,
            Type: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: GroupSearchFilter.to_string(),
            Description: format!("{}{}", r#"search filter for groups e.g. "(&(objectclass=groupOfNames)(memberUid=%s))""#, defaultHelpPostfix(GroupSearchFilter)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: GroupSearchBaseDN.to_string(),
            Description: format!("{}{}", r#"";" separated list of group search base DNs e.g. "dc=myldapserver,dc=com""#, defaultHelpPostfix(GroupSearchBaseDN)),
            Optional: true,
            Type: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: TLSSkipVerify.to_string(),
            Description: format!("{}{}", "trust server TLS without verification", defaultHelpPostfix(TLSSkipVerify)),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ServerInsecure.to_string(),
            Description: format!("{}{}", "allow plain text connection to AD/LDAP server", defaultHelpPostfix(ServerInsecure)),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ServerStartTLS.to_string(),
            Description: format!("{}{}", "use StartTLS connection to AD/LDAP server", defaultHelpPostfix(ServerStartTLS)),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: STSTrustedProxies.to_string(),
            Description: format!("{}{}", "comma/semicolon/whitespace-separated list of trusted proxy IPs or CIDRs whose forwarded client IP headers may be used for LDAP STS rate limiting", defaultHelpPostfix(STSTrustedProxies)),
            Optional: true,
            Type: "list".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: config::Comment.to_string(),
            Description: config::DefaultComment.to_string(),
            Optional: true,
            Type: "sentence".to_string(),
            ..Default::default()
        },
    ])
});
