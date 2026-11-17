//! PORT OF go-src/internal/config/identity/openid/help.go (119 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for OpenID identity feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: DisplayName.to_string(),
            Description: format!("{}{}", "Friendly display name for this Provider/App", defaultHelpPostfix(DisplayName)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ConfigURL.to_string(),
            Description: format!("{}{}", r#"openid discovery document e.g. "https://accounts.google.com/.well-known/openid-configuration""#, defaultHelpPostfix(ConfigURL)),
            Type: "url".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClientID.to_string(),
            Description: format!("{}{}", r#"unique public identifier for apps e.g. "292085223830.apps.googleusercontent.com""#, defaultHelpPostfix(ClientID)),
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClientSecret.to_string(),
            Description: format!("{}{}", "secret for the unique public identifier for apps", defaultHelpPostfix(ClientSecret)),
            Sensitive: true,
            Type: "string".to_string(),
            Secret: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: RolePolicy.to_string(),
            Description: format!("{}{}", r#"Set the IAM access policies applicable to this client application and IDP e.g. "app-bucket-write,app-bucket-list""#, defaultHelpPostfix(RolePolicy)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClaimName.to_string(),
            Description: format!("{}{}", "JWT canned policy claim name", defaultHelpPostfix(ClaimName)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: Scopes.to_string(),
            Description: format!("{}{}", r#"Comma separated list of OpenID scopes for server, defaults to advertised scopes from discovery document e.g. "email,admin""#, defaultHelpPostfix(Scopes)),
            Optional: true,
            Type: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: Vendor.to_string(),
            Description: format!("{}{}", "Specify vendor type for vendor-specific behavior when checking temporary credentials and service accounts on s3.lite", defaultHelpPostfix(Vendor)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClaimUserinfo.to_string(),
            Description: format!("{}{}", "Enable fetching claims from UserInfo Endpoint for authenticated user", defaultHelpPostfix(ClaimUserinfo)),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: KeyCloakRealm.to_string(),
            Description: format!("{}{}", "Specify Keycloak 'realm' name, only honored if vendor was set to 'keycloak' as value, if no realm is specified 'master' is default", defaultHelpPostfix(KeyCloakRealm)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: KeyCloakAdminURL.to_string(),
            Description: format!("{}{}", "Specify Keycloak 'admin' REST API endpoint e.g. http://localhost:8080/auth/admin/", defaultHelpPostfix(KeyCloakAdminURL)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: RedirectURIDynamic.to_string(),
            Description: format!("{}{}", "Enable 'Host' header based dynamic redirect URI", defaultHelpPostfix(RedirectURIDynamic)),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClaimPrefix.to_string(),
            Description: format!("{}{}", r#"[DEPRECATED use 'claim_name'] JWT claim namespace prefix e.g. "customer1/""#, defaultHelpPostfix(ClaimPrefix)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: RedirectURI.to_string(),
            Description: format!("{}{}", "[DEPRECATED use env 'S3LITE_BROWSER_REDIRECT_URL'] Configure custom redirect_uri for OpenID login flow callback", defaultHelpPostfix(RedirectURI)),
            Optional: true,
            Type: "string".to_string(),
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
