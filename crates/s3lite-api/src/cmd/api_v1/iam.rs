//! The `/api/v1` routes of the iam family: account, users, groups, policies and their mappings, service accounts, access keys,
//! tokens, IAM export and import, and the identity providers (LDAP and OpenID).
use super::super::rest_kit::routes::RouteTable;
use super::super::*;
use ::http::Method;

/// A native route handler of a method of the admin handlers; it answers ServerNotInitialized while there is no object layer.
macro_rules! n {
    ($app:expr_2021, $api:expr_2021, $name:ident) => {{
        let api = $api;
        super::super::rest_kit::native_checked($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = adminAPIHandlers { app };
    account_and_users(table, app, api);
    groups_and_policies(table, app, api);
    service_accounts_and_keys(table, app, api);
    identity_providers(table, app, api);
}

fn account_and_users(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::GET], "/account").native(n!(app, api, AccountInfoHandler));
    table.route(&[Method::GET], "/users").native(n!(app, api, ListBucketUsers)).queries(&["bucket", "{bucket:.*}"]);
    table.route(&[Method::GET], "/users").native(n!(app, api, ListUsers));
    table.route(&[Method::GET], "/users/{accessKey}").native(n!(app, api, GetUserInfo));
    table.route(&[Method::PUT], "/users/{accessKey}").native(n!(app, api, AddUser));
    table.route(&[Method::DELETE], "/users/{accessKey}").native(n!(app, api, RemoveUser));
    table.route(&[Method::PUT], "/users/{accessKey}/status").native(n!(app, api, SetUserStatus)).queries(&["status", "{status:.*}"]);
}

fn groups_and_policies(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::GET], "/groups").native(n!(app, api, ListGroups));
    table.route(&[Method::GET], "/groups/{group}").native(n!(app, api, GetGroup));
    table.route(&[Method::PUT], "/groups/{group}/members").native(n!(app, api, UpdateGroupMembers));
    table.route(&[Method::PUT], "/groups/{group}/status").native(n!(app, api, SetGroupStatus)).queries(&["status", "{status:.*}"]);

    table.route(&[Method::GET], "/policies").native(n!(app, api, ListBucketPolicies)).queries(&["bucket", "{bucket:.*}"]);
    table.route(&[Method::GET], "/policies").native(n!(app, api, ListCannedPolicies));
    table.route(&[Method::GET], "/policies/{name}").native(n!(app, api, InfoCannedPolicy));
    table.route(&[Method::PUT], "/policies/{name}").native(n!(app, api, AddCannedPolicy));
    table.route(&[Method::DELETE], "/policies/{name}").native(n!(app, api, RemoveCannedPolicy));

    table.route(&[Method::PUT], "/policy-mappings").native(n!(app, api, SetPolicyForUserOrGroup)).queries(&["policyName", "{policyName:.*}", "userOrGroup", "{userOrGroup:.*}", "isGroup", "{isGroup:true|false}"]);
    table.route(&[Method::GET], "/policy-mappings").native(n!(app, api, ListPolicyMappingEntities));
    table.route(&[Method::POST], "/policy-mappings/{operation}").native(n!(app, api, AttachDetachPolicyBuiltin));
}

fn service_accounts_and_keys(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::PUT], "/service-accounts").native(n!(app, api, AddServiceAccount));
    table.route(&[Method::GET], "/service-accounts").native(n!(app, api, ListServiceAccounts));
    table.route(&[Method::GET], "/service-accounts/{accessKey}").native(n!(app, api, InfoServiceAccount));
    table.route(&[Method::POST], "/service-accounts/{accessKey}").native(n!(app, api, UpdateServiceAccount));
    table.route(&[Method::DELETE], "/service-accounts/{accessKey}").native(n!(app, api, DeleteServiceAccount));
    table.route(&[Method::GET], "/temporary-accounts/{accessKey}").native(n!(app, api, TemporaryAccountInfo));

    table.route(&[Method::GET], "/access-keys").native(n!(app, api, ListAccessKeysBulk)).queries(&["listType", "{listType:.*}"]);
    table.route(&[Method::GET], "/access-keys/{accessKey}").native(n!(app, api, InfoAccessKey));
    table.route(&[Method::DELETE], "/tokens/{userProvider}").native(n!(app, api, RevokeTokens));

    table.route(&[Method::GET], "/iam/export").native(n!(app, api, ExportIAM)).no_compress();
    table.route(&[Method::PUT], "/iam/import").native(n!(app, api, ImportIAMV2)).no_compress();
}

fn identity_providers(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::GET], "/identity-providers/{type}").native(n!(app, api, ListIdentityProviderCfg));
    table.route(&[Method::GET], "/identity-providers/{type}/{name}").native(n!(app, api, GetIdentityProviderCfg));
    table.route(&[Method::PUT], "/identity-providers/{type}/{name}").native(n!(app, api, AddIdentityProviderCfg));
    table.route(&[Method::POST], "/identity-providers/{type}/{name}").native(n!(app, api, UpdateIdentityProviderCfg));
    table.route(&[Method::DELETE], "/identity-providers/{type}/{name}").native(n!(app, api, DeleteIdentityProviderCfg));

    table.route(&[Method::PUT], "/ldap/service-accounts").native(n!(app, api, AddServiceAccountLDAP));
    table.route(&[Method::GET], "/ldap/access-keys").native(n!(app, api, ListAccessKeysLDAP)).queries(&["userDN", "{userDN:.*}"]);
    table.route(&[Method::GET], "/ldap/access-keys").native(n!(app, api, ListAccessKeysLDAPBulk)).queries(&["listType", "{listType:.*}"]);
    table.route(&[Method::GET], "/ldap/policy-mappings").native(n!(app, api, ListLDAPPolicyMappingEntities));
    table.route(&[Method::POST], "/ldap/policy-mappings/{operation}").native(n!(app, api, AttachDetachPolicyLDAP));
    table.route(&[Method::GET], "/openid/access-keys").native(n!(app, api, ListAccessKeysOpenIDBulk)).queries(&["listType", "{listType:.*}"]);
}
