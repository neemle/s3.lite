//! PORT OF go-src/internal/config/identity/openid/help.go (119 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::openid::openid::{
    CLAIM_NAME, CLAIM_PREFIX, CLAIM_USERINFO, CLIENT_ID, CLIENT_SECRET, CONFIG_URL, DEFAULT_KVS,
    DISPLAY_NAME, KEY_CLOAK_ADMIN_URL, KEY_CLOAK_REALM, REDIRECT_URI, REDIRECT_URI_DYNAMIC,
    ROLE_POLICY, SCOPES, VENDOR,
};
use crate::internal::config;

// Help template for OpenID identity feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: DISPLAY_NAME.to_string(),
            description: format!("{}{}", "Friendly display name for this Provider/App", default_help_postfix(DISPLAY_NAME)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CONFIG_URL.to_string(),
            description: format!("{}{}", r#"openid discovery document e.g. "https://accounts.google.com/.well-known/openid-configuration""#, default_help_postfix(CONFIG_URL)),
            type_: "url".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLIENT_ID.to_string(),
            description: format!("{}{}", r#"unique public identifier for apps e.g. "292085223830.apps.googleusercontent.com""#, default_help_postfix(CLIENT_ID)),
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLIENT_SECRET.to_string(),
            description: format!("{}{}", "secret for the unique public identifier for apps", default_help_postfix(CLIENT_SECRET)),
            sensitive: true,
            type_: "string".to_string(),
            secret: true,
            ..Default::default()
        },
        config::HelpKV {
            key: ROLE_POLICY.to_string(),
            description: format!("{}{}", r#"Set the IAM access policies applicable to this client application and IDP e.g. "app-bucket-write,app-bucket-list""#, default_help_postfix(ROLE_POLICY)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLAIM_NAME.to_string(),
            description: format!("{}{}", "JWT canned policy claim name", default_help_postfix(CLAIM_NAME)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: SCOPES.to_string(),
            description: format!("{}{}", r#"Comma separated list of OpenID scopes for server, defaults to advertised scopes from discovery document e.g. "email,admin""#, default_help_postfix(SCOPES)),
            optional: true,
            type_: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: VENDOR.to_string(),
            description: format!("{}{}", "Specify vendor type for vendor-specific behavior when checking temporary credentials and service accounts on s3.lite", default_help_postfix(VENDOR)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLAIM_USERINFO.to_string(),
            description: format!("{}{}", "Enable fetching claims from UserInfo Endpoint for authenticated user", default_help_postfix(CLAIM_USERINFO)),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: KEY_CLOAK_REALM.to_string(),
            description: format!("{}{}", "Specify Keycloak 'realm' name, only honored if vendor was set to 'keycloak' as value, if no realm is specified 'master' is default", default_help_postfix(KEY_CLOAK_REALM)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: KEY_CLOAK_ADMIN_URL.to_string(),
            description: format!("{}{}", "Specify Keycloak 'admin' REST API endpoint e.g. http://localhost:8080/auth/admin/", default_help_postfix(KEY_CLOAK_ADMIN_URL)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: REDIRECT_URI_DYNAMIC.to_string(),
            description: format!("{}{}", "Enable 'Host' header based dynamic redirect URI", default_help_postfix(REDIRECT_URI_DYNAMIC)),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLAIM_PREFIX.to_string(),
            description: format!("{}{}", r#"[DEPRECATED use 'claim_name'] JWT claim namespace prefix e.g. "customer1/""#, default_help_postfix(CLAIM_PREFIX)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: REDIRECT_URI.to_string(),
            description: format!("{}{}", "[DEPRECATED use env 'S3LITE_BROWSER_REDIRECT_URL'] Configure custom redirect_uri for OpenID login flow callback", default_help_postfix(REDIRECT_URI)),
            optional: true,
            type_: "string".to_string(),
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
