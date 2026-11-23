//! PORT OF go-src/cmd/admin-handlers-idp-openid.go (248 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::admin_handlers_users::{access_key_info, access_key_list_kinds};
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::hubs::iam::{
    CredentialLookup, IdentityProviderSettings, PolicyEntityQueries, RequestAuthorizer,
    TemporaryCredentials, openid,
};
use s3lite_s3client::pkg::credentials;
use s3lite_services::cmd::{
    AuthPorts, BucketPolicyQueries, BucketVersioningQueries, ErrorCodeMapExt, IamHandle,
    ROLE_ARN_CLAIM, SUB_CLAIM, SrDepsPorts, iam,
};
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_ACCESS_DENIED, ERR_ADMIN_NO_SUCH_CONFIG_TARGET, ERR_ADMIN_OPEN_ID_NOT_ENABLED,
    ERR_INVALID_REQUEST,
};
use std::collections::HashMap;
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
use super::rest_kit::{AdminCall, AdminErr, AdminResult, parent_or_self};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

pub(crate) const DUMMY_ROLE_ARN: &str = "dummy-internal";

type Failable<T> = std::result::Result<T, AdminErr>;

/// The users of the access key lists, per config name.
type OpenIDUsers = HashMap<String, HashMap<String, admin_types::OpenIDUserAccessKeys>>;

impl AdminAPIHandlers {
    // ListAccessKeysOpenIDBulk - GET /api/v1/openid/access-keys?listType=...[&configName=...|&allConfigs=true][&users=...|&all=true]
    pub(crate) async fn list_access_keys_open_id_bulk(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        if !self.app.iam.iam_sys.open_id_config().read().enabled {
            return Err(call.fail(ERR_ADMIN_OPEN_ID_NOT_ENABLED));
        }
        let user_list = self.openid_requested_users(&call, &credentials, owner).await?;
        let kinds = access_key_list_kinds(&call.form("listType")).ok_or_else(|| call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid list type")))))?;
        let all_configs = call.form("allConfigs") == "true";
        let cfg_name = Some(call.form("configName")).filter(|n| !n.is_empty()).unwrap_or_else(|| admin_types::DEFAULT.to_string());
        let (role_arn_map, mut cfg_to_users_map) = self.openid_targets(&call, all_configs, &cfg_name)?;
        let access_keys = call.or_fail(self.app.iam.iam_sys.list_all_access_keys(&call.ctx).await)?;
        // skip the keys that are not of the type we want
        for access_key in access_keys.iter().filter(|k| if k.is_service_account() { kinds.1 } else { kinds.0 }) {
            if let Some(matching_cfg_name) = openid_config_of(&*self.app.iam.iam_sys, access_key, &role_arn_map) {
                self.add_open_id_key(&mut cfg_to_users_map, &matching_cfg_name, access_key, &user_list);
            }
        }
        call.ok_json(&openid_response(cfg_to_users_map))
    }

    /// The users the request lists the keys of (the caller alone without any), after the checks of what the caller may list.
    async fn openid_requested_users(&self, call: &AdminCall, cred: &auth::Credentials, owner: bool) -> Failable<Vec<String>> {
        let mut user_list = call.request.form_values("users");
        let is_all = call.form("all") == "true";
        // This should be checked on client side, so return generic error
        if is_all && !user_list.is_empty() {
            return Err(call.fail(ERR_INVALID_REQUEST));
        }
        let mut self_only = !is_all && user_list.is_empty();
        if is_all {
            // Empty user list and not self, list access keys for all users
            if !call.is_allowed(call.args(cred, owner, policy::LIST_USERS_ADMIN_ACTION)).await {
                return Err(call.fail(ERR_ACCESS_DENIED));
            }
        } else if user_list.len() == 1 && user_list[0] == cred.parent_user {
            self_only = true;
        }
        let mut args = call.args(cred, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = self_only;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        if self_only && user_list.is_empty() {
            user_list.push(parent_or_self(cred).to_string());
        }
        Ok(user_list)
    }

    /// The role ARN (the dummy one for a claim-based provider) to the name of each config asked for, and the empty user lists.
    fn openid_targets(&self, call: &AdminCall, all_configs: bool, cfg_name: &str) -> Failable<(HashMap<String, String>, OpenIDUsers)> {
        let server_config = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let configs = self.app.iam.iam_sys.open_id_config().read().get_config_list(&server_config).expect("the identity sub-systems are registered by the boot");
        let mut role_arn_map = HashMap::new();
        let mut cfg_to_users_map = HashMap::new();
        for config in configs.iter().filter(|config| all_configs || cfg_name == config.name) {
            let arn = Some(config.role_arn.clone()).filter(|arn| !arn.is_empty()).unwrap_or_else(|| DUMMY_ROLE_ARN.to_string());
            role_arn_map.insert(arn, config.name.clone());
            cfg_to_users_map.insert(config.name.clone(), HashMap::new());
        }
        if role_arn_map.is_empty() {
            return Err(call.fail(ERR_ADMIN_NO_SUCH_CONFIG_TARGET));
        }
        Ok((role_arn_map, cfg_to_users_map))
    }

    /// Adds the access key to its user of the config, unless the request names other users.
    fn add_open_id_key(&self, cfg_to_users_map: &mut OpenIDUsers, cfg_name: &str, access_key: &auth::Credentials, user_list: &[String]) {
        let openid = self.app.iam.iam_sys.open_id_config().read();
        let claim = |name: String| if name.is_empty() { String::new() } else { access_key.claims.get(&name).and_then(|claim_value| claim_value.as_str()).unwrap_or_default().to_string() };
        let id = claim(openid.get_user_id_claim(cfg_name));
        if !user_list.is_empty() && !user_list.contains(&access_key.parent_user) && !user_list.contains(&id) {
            return; // skip if not in the user list
        }
        let user = cfg_to_users_map.entry(cfg_name.to_string()).or_default().entry(access_key.parent_user.clone()).or_insert_with(|| admin_types::OpenIDUserAccessKeys {
            srv_access_key: access_key.parent_user.clone(),
            id: id.clone(),
            readable_name: claim(openid.get_user_readable_claim(cfg_name)),
            ..Default::default()
        });
        let info = access_key_info(access_key);
        if access_key.is_service_account() {
            user.service_accounts.push(info);
        } else {
            user.sts_keys.push(info);
        }
    }
}

/// The name of the config an access key belongs to: OpenID access keys have a sub claim, and a role ARN or a policy claim
/// (claim-based providers are under the dummy ARN).
fn openid_config_of(iam: &dyn IamHandle, access_key: &auth::Credentials, role_arn_map: &HashMap<String, String>) -> Option<String> {
    if !access_key.claims.contains_key(SUB_CLAIM) {
        return None;
    }
    let arn = match access_key.claims.get(ROLE_ARN_CLAIM).and_then(|claim_value| claim_value.as_str()) {
        Some(arn) => arn.to_string(),
        None if access_key.claims.contains_key(&iam.iam_policy_claim_name_open_id()) => DUMMY_ROLE_ARN.to_string(),
        None => return None,
    };
    role_arn_map.get(&arn).cloned()
}

/// The configs with their users, both sorted by name.
fn openid_response(cfg_to_users_map: OpenIDUsers) -> Vec<admin_types::ListAccessKeysOpenIDResp> {
    let mut response: Vec<_> = cfg_to_users_map
        .into_iter()
        .map(|(config_name, users_map)| {
            let mut users: Vec<_> = users_map.into_values().collect();
            users.sort_by(|left, right| left.srv_access_key.cmp(&right.srv_access_key));
            admin_types::ListAccessKeysOpenIDResp { config_name, users }
        })
        .collect();
    response.sort_by(|left, right| left.config_name.cmp(&right.config_name));
    response
}
