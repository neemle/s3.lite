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
use crate::cmd::admin_handlers_users::constants::MAX_GROUP_UPDATE_BODY;
use crate::cmd::admin_handlers_users::item_account::{group_change_item, set_group_status_admin_action, set_user_status_admin_action, user_change_item};
use crate::cmd::admin_handlers_users::service_policy::policy_indented;

impl AdminAPIHandlers {
// RemoveUser - DELETE /api/v1/users/{accessKey}
    pub(crate) async fn remove_user(&self, call: AdminCall) -> AdminResult {
        let (_, credentials) = call.auth(policy::DELETE_USER_ADMIN_ACTION).await?;
        let access_key = call.var("accessKey");
        let iam = &self.app.iam.iam_sys;
        // Neither temporary credentials nor service accounts: this API removes internal users only.
        // (the user is known by now: the lookup of its kind cannot fail)
        let is_temp = call.or_fail(iam.is_temp_user(&access_key))?.0;
        if is_temp || iam.is_service_account(&access_key).is_ok_and(|(is_service_account, _)| is_service_account) {
            return Err(call.not_allowed());
        }
        // Nobody removes themselves (the root user is no user of the IAM, the check above refuses it).
        if access_key == credentials.access_key {
            return Err(call.not_allowed());
        }
        call.or_fail(iam.delete_user(&call.ctx, &access_key, true).await)?;
        call.iam_hook(user_change_item(&access_key, None, true, utc_now())).await;
        call.ok()
    }

// ListBucketUsers - GET /api/v1/users?bucket={bucket}
    pub async fn list_bucket_users(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_USERS_ADMIN_ACTION).await?;
        let users = call.or_fail(self.app.iam.iam_sys.list_bucket_users(&call.ctx, &call.form("bucket")).await)?;
        call.ok_json(&users)
    }

// ListUsers - GET /api/v1/users
    pub async fn list_users(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_USERS_ADMIN_ACTION).await?;
        let iam = &self.app.iam.iam_sys;
        let mut all_credentials = call.or_fail(iam.list_users(&call.ctx).await)?;
        // Add ldap users which have mapped policies if in LDAP mode
        // (the IAM without LDAP refuses to list them, and the mappings of the LDAP users are listed from the documents that
        // the IAM has loaded)
        if let Ok(ldap_users) = iam.list_ldap_users(&call.ctx).await {
            all_credentials.extend(ldap_users);
        }
        call.ok_json(&all_credentials)
    }

// GetUserInfo - GET /api/v1/users/{accessKey}
    pub async fn get_user_info(&self, call: AdminCall) -> AdminResult {
        let name = call.var("accessKey");
        let (credentials, owner) = call.signed().await?;
        let mut args = call.args(&credentials, owner, policy::GET_USER_ADMIN_ACTION);
        args.deny_only = name == credentials.access_key;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let user_info = call.or_fail(self.app.iam.iam_sys.get_user_info(&call.ctx, &name).await)?;
        call.ok_json(&user_info)
    }

// UpdateGroupMembers - PUT /api/v1/groups/{group}/members
    pub(crate) async fn update_group_members(&self, mut call: AdminCall) -> AdminResult {
        call.auth(policy::ADD_USER_TO_GROUP_ADMIN_ACTION).await?;
        let mut upd_req: admin_types::GroupAddRemove = call.json_body(MAX_GROUP_UPDATE_BODY).await?;
        upd_req.group = call.var("group");
        self.check_group_members(&call, &upd_req.members)?;
        let updated_at = self.apply_group_update(&call, &upd_req).await?;
        call.iam_hook(group_change_item(upd_req, updated_at)).await;
        call.ok()
    }

/// Temporary credentials and the root credential are not group members.
    pub(super) fn check_group_members(&self, call: &AdminCall, members: &[String]) -> std::result::Result<(), AdminErr> {
        for member in members {
            let temp = match self.app.iam.iam_sys.is_temp_user(member) {
                Ok((ok, _)) => ok,
                Err(error) if err_eq!(error, IamError::NoSuchUser) => false,
                Err(error) => return Err(call.fail_err(&error)),
            };
            if temp || *member == self.app.iam.active_cred.read().access_key {
                return Err(call.not_allowed());
            }
        }
        Ok(())
    }

/// Adds the members to the group or removes them, and returns the time of the change.
    pub(super) async fn apply_group_update(&self, call: &AdminCall, upd_req: &admin_types::GroupAddRemove) -> std::result::Result<Timestamp, AdminErr> {
        let iam = &self.app.iam.iam_sys;
        if upd_req.is_remove {
            let (updated_at, res) = iam.remove_users_from_group(&call.ctx, &upd_req.group, upd_req.members.clone()).await;
            return call.or_fail(res.map(|()| updated_at));
        }
        // A new group name must not begin or end with a space.
        if let Err(gerr) = iam.get_group_description(&upd_req.group).await
            && err_eq!(gerr, IamError::NoSuchGroup)
            && has_space_be(&upd_req.group)
        {
            return Err(call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT));
        }
        // No internal group manipulation in this API when LDAP is enabled.
        if iam.ldap_config().read().enabled() {
            return Err(call.not_allowed());
        }
        call.or_fail(iam.add_users_to_group(&call.ctx, &upd_req.group, upd_req.members.clone()).await)
    }

// GetGroup - GET /api/v1/groups/{group}
    pub(crate) async fn get_group(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::GET_GROUP_ADMIN_ACTION).await?;
        let gdesc = call.or_fail(self.app.iam.iam_sys.get_group_description(&call.var("group")).await)?;
        call.ok_json(&gdesc)
    }

// ListGroups - GET /api/v1/groups
    pub async fn list_groups(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_GROUPS_ADMIN_ACTION).await?;
        let groups = call.or_fail(self.app.iam.iam_sys.list_groups(&call.ctx).await)?;
        call.ok_json(&groups)
    }
}

impl AdminAPIHandlers {
// SetGroupStatus - PUT /api/v1/groups/{group}/status?status=enabled
    pub async fn set_group_status(&self, call: AdminCall) -> AdminResult {
        let (group, status) = (call.var("group"), call.form("status"));
        call.auth(set_group_status_admin_action(&status)).await?;
        let enabled = match status.as_str() {
            status if status == STATUS_ENABLED => true,
            status if status == STATUS_DISABLED => false,
            _ => return Err(call.fail_err(&Error::new(RequestError::InvalidArgument))),
        };
        let updated_at = call.or_fail(self.app.iam.iam_sys.set_group_status(&call.ctx, &group, enabled).await)?;
        let update_req = admin_types::GroupAddRemove { group: group, status: admin_types::GroupStatus::from(status.as_str()), is_remove: false, ..Default::default() };
        call.iam_hook(group_change_item(update_req, updated_at)).await;
        call.ok()
    }
}

impl AdminAPIHandlers {
pub async fn set_user_status(&self, call: AdminCall) -> AdminResult {
        let (access_key, status) = (call.var("accessKey"), call.form("status"));
        let (_, creds) = call.auth(set_user_status_admin_action(&status)).await?;
        // you cannot enable or disable yourself.
        if access_key == creds.access_key {
            return Err(call.fail_err(&Error::new(RequestError::InvalidArgument)));
        }
        let status = admin_types::AccountStatus::from(status.as_str());
        let updated_at = call.or_fail(self.app.iam.iam_sys.set_user_status(&call.ctx, &access_key, status.clone()).await)?;
        let user_req = admin_types::AddOrUpdateUserReq { status: status, ..Default::default() };
        call.iam_hook(user_change_item(&access_key, Some(user_req), false, updated_at)).await;
        call.ok()
    }

// AddUser - PUT /api/v1/users/{accessKey}
    pub async fn add_user(&self, mut call: AdminCall) -> AdminResult {
        let access_key = call.var("accessKey");
        let (credentials, owner) = call.signed().await?;
        self.check_add_user_target(&call, &credentials, &access_key).await?;
        let check_deny_only = access_key == credentials.access_key;
        let action = if check_deny_only { policy::CHANGE_MY_PASSWORD_ADMIN_ACTION } else { policy::CREATE_USER_ADMIN_ACTION };
        let mut args = call.args(&credentials, owner, action);
        args.deny_only = check_deny_only;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let ureq: admin_types::AddOrUpdateUserReq = call.json_body(MAX_E_CONFIG_JSON_SIZE).await?;
        // We don't allow internal user creation with LDAP enabled for now.
        if self.app.iam.iam_sys.ldap_config().read().enabled() {
            return Err(call.not_allowed());
        }
        let updated_at = call.or_fail(self.app.iam.iam_sys.create_user(&call.ctx, &access_key, ureq.clone()).await)?;
        call.iam_hook(user_change_item(&access_key, Some(ureq), false, updated_at)).await;
        call.ok()
    }

/// The access key must be a name this API may add or update a user under.
    pub(super) async fn check_add_user_target(&self, call: &AdminCall, cred: &auth::Credentials, access_key: &str) -> std::result::Result<(), AdminErr> {
        // Not allowed to add a user with same access key as root credential
        if access_key == self.app.iam.active_cred.read().access_key {
            return Err(call.fail(ERR_ADD_USER_INVALID_ARGUMENT));
        }
        let (user, exists) = self.app.iam.iam_sys.get_user(&call.ctx, access_key).await;
        // Updating STS credential is not allowed, and this API does not support updating service accounts.
        if exists && (user.credentials.is_temp() || user.credentials.is_service_account()) {
            return Err(call.fail(ERR_ADD_USER_INVALID_ARGUMENT));
        }
        // Incoming access key matches parent user then we should reject password change requests.
        if (cred.is_temp() || cred.is_service_account()) && cred.parent_user == access_key {
            return Err(call.fail(ERR_ADD_USER_INVALID_ARGUMENT));
        }
        // Check if accessKey has beginning and end space characters, this only applies to new users.
        if !exists && has_space_be(access_key) {
            return Err(call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT));
        }
        Ok(())
    }

// TemporaryAccountInfo - GET /api/v1/temporary-accounts/{accessKey}
    pub(crate) async fn temporary_account_info(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let access_key = call.var("accessKey");
        let args = call.args(&credentials, owner, policy::LIST_TEMPORARY_ACCOUNTS_ADMIN_ACTION);
        if !call.is_allowed(args.clone()).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let (sts_account, session_policy) = call.or_fail(self.app.iam.iam_sys.get_temporary_account(&call.ctx, &access_key).await)?;
        let sts_account_policy = match &session_policy {
            Some(session_policy) => session_policy.clone(),
            None => self.attached_or_claimed_policy(&call, &sts_account, &args).await?,
        };
        let policy_json = policy_indented(&sts_account_policy);
        let info_resp = admin_types::TemporaryAccountInfoResp {
            parent_user: sts_account.parent_user.clone(),
            account_status: sts_account.status.clone(),
            implied_policy: session_policy.is_none(),
            policy: String::from_utf8_lossy(&policy_json).to_string(),
            expiration: Some(sts_account.expiration),
            ..Default::default()
        };
        call.ok_json(&info_resp)
    }

/// The policies attached to the parent user of the account and its groups, or those the claims of the caller name, combined.
    pub(super) async fn attached_or_claimed_policy(&self, call: &AdminCall, sts_account: &auth::Credentials, args: &policy::Args) -> std::result::Result<policy::Policy, AdminErr> {
        let iam = &self.app.iam.iam_sys;
        let mut policies_names = call.or_fail(iam.policy_db_get(&sts_account.parent_user, &sts_account.groups).await)?;
        if policies_names.is_empty() {
            policies_names = args.get_policies(&iam.iam_policy_claim_name_open_id()).0.to_slice();
        }
        call.or_fail(iam.get_combined_policy(&policies_names).await)
    }
}
