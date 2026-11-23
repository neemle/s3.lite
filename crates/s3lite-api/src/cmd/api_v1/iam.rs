//! The `/api/v1` routes of the iam family: account, users, groups, policies and their mappings, service accounts, access keys,
//! tokens, IAM export and import, and the identity providers (LDAP and OpenID).
use super::super::rest_kit::routes::RouteTable;
use crate::cmd::rest_kit;
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_services::cmd::{AppState, api};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use ::http::Method;

/// A native route handler of a method of the admin handlers; it answers ServerNotInitialized while there is no object layer.
macro_rules! n {
    ($app:expr_2021, $api:expr_2021, $name:ident, $name_label:literal) => {{
        let api = $api;
        super::super::rest_kit::native_checked($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = AdminAPIHandlers::of(app);
    account_and_users(table, app, api);
    groups_and_policies(table, app, api);
    service_accounts_and_keys(table, app, api);
    identity_providers(table, app, api);
}

fn account_and_users(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::GET], "/account").native(n!(app, api, account_info_handler, "AccountInfoHandler"));
    table.route(&[Method::GET], "/users").native(n!(app, api, list_bucket_users, "ListBucketUsers")).queries(&["bucket", "{bucket:.*}"]);
    table.route(&[Method::GET], "/users").native(n!(app, api, list_users, "ListUsers"));
    table.route(&[Method::GET], "/users/{accessKey}").native(n!(app, api, get_user_info, "GetUserInfo"));
    table.route(&[Method::PUT], "/users/{accessKey}").native(n!(app, api, add_user, "AddUser"));
    table.route(&[Method::DELETE], "/users/{accessKey}").native(n!(app, api, remove_user, "RemoveUser"));
    table.route(&[Method::PUT], "/users/{accessKey}/status").native(n!(app, api, set_user_status, "SetUserStatus")).queries(&["status", "{status:.*}"]);
}

fn groups_and_policies(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::GET], "/groups").native(n!(app, api, list_groups, "ListGroups"));
    table.route(&[Method::GET], "/groups/{group}").native(n!(app, api, get_group, "GetGroup"));
    table.route(&[Method::PUT], "/groups/{group}/members").native(n!(app, api, update_group_members, "UpdateGroupMembers"));
    table.route(&[Method::PUT], "/groups/{group}/status").native(n!(app, api, set_group_status, "SetGroupStatus")).queries(&["status", "{status:.*}"]);

    table.route(&[Method::GET], "/policies").native(n!(app, api, list_bucket_policies, "ListBucketPolicies")).queries(&["bucket", "{bucket:.*}"]);
    table.route(&[Method::GET], "/policies").native(n!(app, api, list_canned_policies, "ListCannedPolicies"));
    table.route(&[Method::GET], "/policies/{name}").native(n!(app, api, info_canned_policy, "InfoCannedPolicy"));
    table.route(&[Method::PUT], "/policies/{name}").native(n!(app, api, add_canned_policy, "AddCannedPolicy"));
    table.route(&[Method::DELETE], "/policies/{name}").native(n!(app, api, remove_canned_policy, "RemoveCannedPolicy"));

    table.route(&[Method::PUT], "/policy-mappings").native(n!(app, api, set_policy_for_user_or_group, "SetPolicyForUserOrGroup")).queries(&["policyName", "{policyName:.*}", "userOrGroup", "{userOrGroup:.*}", "isGroup", "{isGroup:true|false}"]);
    table.route(&[Method::GET], "/policy-mappings").native(n!(app, api, list_policy_mapping_entities, "ListPolicyMappingEntities"));
    table.route(&[Method::POST], "/policy-mappings/{operation}").native(n!(app, api, attach_detach_policy_builtin, "AttachDetachPolicyBuiltin"));
}

fn service_accounts_and_keys(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::PUT], "/service-accounts").native(n!(app, api, add_service_account, "AddServiceAccount"));
    table.route(&[Method::GET], "/service-accounts").native(n!(app, api, list_service_accounts, "ListServiceAccounts"));
    table.route(&[Method::GET], "/service-accounts/{accessKey}").native(n!(app, api, info_service_account, "InfoServiceAccount"));
    table.route(&[Method::POST], "/service-accounts/{accessKey}").native(n!(app, api, update_service_account, "UpdateServiceAccount"));
    table.route(&[Method::DELETE], "/service-accounts/{accessKey}").native(n!(app, api, delete_service_account, "DeleteServiceAccount"));
    table.route(&[Method::GET], "/temporary-accounts/{accessKey}").native(n!(app, api, temporary_account_info, "TemporaryAccountInfo"));

    table.route(&[Method::GET], "/access-keys").native(n!(app, api, list_access_keys_bulk, "ListAccessKeysBulk")).queries(&["listType", "{listType:.*}"]);
    table.route(&[Method::GET], "/access-keys/{accessKey}").native(n!(app, api, info_access_key, "InfoAccessKey"));
    table.route(&[Method::DELETE], "/tokens/{userProvider}").native(n!(app, api, revoke_tokens, "RevokeTokens"));

    table.route(&[Method::GET], "/iam/export").native(n!(app, api, export_iam, "ExportIAM")).no_compress();
    table.route(&[Method::PUT], "/iam/import").native(n!(app, api, import_iamv2, "ImportIAMV2")).no_compress();
}

fn identity_providers(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::GET], "/identity-providers/{type}").native(n!(app, api, list_identity_provider_cfg, "ListIdentityProviderCfg"));
    table.route(&[Method::GET], "/identity-providers/{type}/{name}").native(n!(app, api, get_identity_provider_cfg, "GetIdentityProviderCfg"));
    table.route(&[Method::PUT], "/identity-providers/{type}/{name}").native(n!(app, api, add_identity_provider_cfg, "AddIdentityProviderCfg"));
    table.route(&[Method::POST], "/identity-providers/{type}/{name}").native(n!(app, api, update_identity_provider_cfg, "UpdateIdentityProviderCfg"));
    table.route(&[Method::DELETE], "/identity-providers/{type}/{name}").native(n!(app, api, delete_identity_provider_cfg, "DeleteIdentityProviderCfg"));

    table.route(&[Method::PUT], "/ldap/service-accounts").native(n!(app, api, add_service_account_ldap, "AddServiceAccountLDAP"));
    table.route(&[Method::GET], "/ldap/access-keys").native(n!(app, api, list_access_keys_ldap, "ListAccessKeysLDAP")).queries(&["userDN", "{userDN:.*}"]);
    table.route(&[Method::GET], "/ldap/access-keys").native(n!(app, api, list_access_keys_ldap_bulk, "ListAccessKeysLDAPBulk")).queries(&["listType", "{listType:.*}"]);
    table.route(&[Method::GET], "/ldap/policy-mappings").native(n!(app, api, list_ldap_policy_mapping_entities, "ListLDAPPolicyMappingEntities"));
    table.route(&[Method::POST], "/ldap/policy-mappings/{operation}").native(n!(app, api, attach_detach_policy_ldap, "AttachDetachPolicyLDAP"));
    table.route(&[Method::GET], "/openid/access-keys").native(n!(app, api, list_access_keys_open_id_bulk, "ListAccessKeysOpenIDBulk")).queries(&["listType", "{listType:.*}"]);
}
