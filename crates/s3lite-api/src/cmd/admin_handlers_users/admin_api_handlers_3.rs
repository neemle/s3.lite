use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;
use crate::cmd::admin_handlers_users::item_account::{access_key_info, access_key_list_kinds, deleted_service_account_item, service_account_info};
use crate::cmd::admin_handlers_users::service_policy::{can_manage_root_credentials, is_allowed_service_account_action, policy_indented};
use crate::cmd::admin_handlers_users::failable::Failable;

impl AdminAPIHandlers {
// InfoServiceAccount - GET /api/v1/service-accounts/{accessKey}
    pub(crate) async fn info_service_account(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let access_key = call.var("accessKey");
        let (svc_account, session_policy) = call.or_fail(self.app.iam.iam_sys.get_service_account(&call.ctx, &access_key).await)?;
        let mut args = call.args(&credentials, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = parent_or_self(&credentials) == svc_account.parent_user;
        if !is_allowed_service_account_action(&self.app.iam, &credentials, args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        // if session policy is nil or empty, then it is implied policy
        let implied_policy = session_policy.as_ref().is_none_or(|sp| sp.version.is_empty() && sp.statements.is_empty());
        let svc_account_policy = match session_policy {
            Some(sp) if !implied_policy => sp,
            _ => self.attached_policy(&call, &svc_account).await?,
        };
        let policy_json = policy_indented(&svc_account_policy);
        let info_resp = admin_types::InfoServiceAccountResp {
            parent_user: svc_account.parent_user.clone(),
            name: svc_account.name.clone(),
            description: svc_account.description.clone(),
            account_status: svc_account.status.clone(),
            implied_policy: implied_policy,
            policy: String::from_utf8_lossy(&policy_json).to_string(),
            expiration: Some(svc_account.expiration).filter(|exp| !exp.is_zero() && *exp != *TIME_SENTINEL),
            ..Default::default()
        };
        call.ok_json(&info_resp)
    }

/// The policies attached to the parent user of the account and its groups, combined.
    pub(super) async fn attached_policy(&self, call: &AdminCall, svc_account: &auth::Credentials) -> Failable<policy::Policy> {
        let iam = &self.app.iam.iam_sys;
        let policies_names = call.or_fail(iam.policy_db_get(&svc_account.parent_user, &svc_account.groups).await)?;
        call.or_fail(iam.get_combined_policy(&policies_names).await)
    }

// ListServiceAccounts - GET /api/v1/service-accounts
    pub async fn list_service_accounts(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let self_user = parent_or_self(&credentials).to_string();
        let user = call.form("user");
        let self_only = user.is_empty() || user == credentials.access_key || user == self_user;
        let mut args = call.args(&credentials, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = self_only;
        if !is_allowed_service_account_action(&self.app.iam, &credentials, args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let target_account = if self_only { self_user } else { user };
        let service_accounts = call.or_fail(self.app.iam.iam_sys.list_service_accounts(&call.ctx, &target_account).await)?;
        let accounts = service_accounts.iter().map(service_account_info).collect();
        call.ok_json(&admin_types::ListServiceAccountsResp { accounts: accounts, ..Default::default() })
    }

// DeleteServiceAccount - DELETE /api/v1/service-accounts/{accessKey}
    pub async fn delete_service_account(&self, call: AdminCall) -> AdminResult {
        if !self.app.iam.iam_sys.initialized() {
            return Err(call.fail(ERR_SERVER_NOT_INITIALIZED));
        }
        let (cred, owner) = call.signed().await?;
        let service_account = call.var("accessKey");
        if service_account == SITE_REPLICATOR_SVC_ACC && self.app.repl.site_replication_sys.is_enabled() {
            return Err(call.fail(ERR_INVALID_ARGUMENT));
        }
        // Deletion needs the stored identity, not a valid token or session policy. Keep disabled, expired and damaged service
        // accounts removable, and retain their parent for authorization and the site replication hook below.
        let (stored, found) = self.app.iam.store().get_user(&service_account);
        if !found || !stored.credentials.is_service_account() {
            return Err(call.fail(ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND));
        }
        let svc_account = stored.credentials;
        self.authorize_delete(&call, (&cred, owner), &svc_account).await?;
        call.or_fail(self.app.iam.iam_sys.delete_service_account(&call.ctx, &service_account, true).await)?;
        // Call site replication hook - non-root user accounts are replicated.
        if svc_account.parent_user != self.app.iam.active_cred.read().access_key {
            call.iam_hook(deleted_service_account_item(&service_account)).await;
        }
        call.ok()
    }

/// The caller may remove the account of their own, or when the action is allowed; the existence of another user's account
    /// stays hidden from the caller who may not remove it.
    pub(super) async fn authorize_delete(&self, call: &AdminCall, caller: (&auth::Credentials, bool), svc_account: &auth::Credentials) -> Failable<()> {
        let (cred, owner) = caller;
        let is_self = parent_or_self(cred) == svc_account.parent_user;
        let mut args = call.args(cred, owner, policy::REMOVE_SERVICE_ACCOUNT_ADMIN_ACTION);
        args.deny_only = is_self;
        if !is_allowed_service_account_action(&self.app.iam, cred, args).await {
            return Err(call.fail(if is_self { ERR_ACCESS_DENIED } else { ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND }));
        }
        let root_account = svc_account.parent_user == self.app.iam.active_cred.read().access_key && !can_manage_root_credentials(&self.app.iam, cred);
        if self.app.iam.authz_plugin().is_none() && root_account {
            return Err(call.fail(ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND));
        }
        Ok(())
    }
}

impl AdminAPIHandlers {
// ListAccessKeysBulk - GET /api/v1/access-keys
    pub(crate) async fn list_access_keys_bulk(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let (is_all, users) = self.bulk_requested_users(&call, &credentials, owner).await?;
        let kinds = access_key_list_kinds(&call.form("listType")).ok_or_else(|| call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid list type")))))?;
        let checked_user_list = self.checked_users(&call, is_all, users).await?;
        let mut access_key_map: HashMap<String, admin_types::ListAccessKeysResp> = HashMap::new();
        for user in checked_user_list {
            if let Some(access_keys) = self.user_access_keys(&call, &user, kinds).await {
                access_key_map.insert(user, access_keys);
            }
        }
        call.ok_json(&access_key_map)
    }

/// Whether the request asks for all users, and the users it names (the caller alone without any), after the checks of what
    /// the caller may list.
    pub(super) async fn bulk_requested_users(&self, call: &AdminCall, cred: &auth::Credentials, owner: bool) -> Failable<(bool, Vec<String>)> {
        let mut users = call.request.form_values("users");
        let is_all = call.form("all") == "true";
        // This should be checked on client side, so return generic error
        if is_all && !users.is_empty() {
            return Err(call.fail(ERR_INVALID_REQUEST));
        }
        let mut self_only = !is_all && users.is_empty();
        if is_all {
            // Empty user list and not self, list access keys for all users
            if !call.is_allowed(call.args(cred, owner, policy::LIST_USERS_ADMIN_ACTION)).await {
                return Err(call.fail(ERR_ACCESS_DENIED));
            }
        } else if users.len() == 1 && (users[0] == cred.access_key || users[0] == cred.parent_user) {
            self_only = true;
        }
        let mut args = call.args(cred, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = self_only;
        if !is_allowed_service_account_action(&self.app.iam, cred, args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        if self_only {
            users = vec![parent_or_self(cred).to_string()];
        }
        Ok((is_all, users))
    }

/// The users to list: all users and the root user, or those of the request that exist.
    pub(super) async fn checked_users(&self, call: &AdminCall, is_all: bool, users: Vec<String>) -> Failable<Vec<String>> {
        let iam = &self.app.iam.iam_sys;
        if is_all {
            let mut all: Vec<String> = call.or_fail(iam.list_users(&call.ctx).await)?.into_keys().collect();
            all.push(self.app.iam.active_cred.read().access_key.clone());
            return Ok(all);
        }
        let mut checked = Vec::new();
        for user in users {
            if iam.get_user(&call.ctx, &user).await.1 {
                checked.push(user);
            }
        }
        Ok(checked)
    }

/// The access keys of the kinds of one user; none when the list is for one kind only and the user has no key of it. The
    /// lists come from the IAM that answered for the users already: a list that cannot be read is an empty one.
    pub(super) async fn user_access_keys(&self, call: &AdminCall, user: &str, kinds: (bool, bool)) -> Option<admin_types::ListAccessKeysResp> {
        let (list_sts_keys, list_service_accounts) = kinds;
        let iam = &self.app.iam.iam_sys;
        let mut access_keys = admin_types::ListAccessKeysResp::default();
        if list_sts_keys {
            let sts_keys = iam.list_sts_accounts(&call.ctx, user).await.unwrap_or_default();
            access_keys.sts_keys.extend(sts_keys.iter().map(access_key_info));
            if !list_service_accounts && sts_keys.is_empty() {
                return None;
            }
        }
        if list_service_accounts {
            let service_accounts = iam.list_service_accounts(&call.ctx, user).await.unwrap_or_default();
            access_keys.service_accounts.extend(service_accounts.iter().map(access_key_info));
            if !list_sts_keys && service_accounts.is_empty() {
                return None;
            }
        }
        Some(access_keys)
    }
}
