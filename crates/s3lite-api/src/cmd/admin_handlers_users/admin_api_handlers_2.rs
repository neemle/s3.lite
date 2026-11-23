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
use crate::cmd::admin_handlers_users::item_account::{add_service_account_resp, new_service_account_item, updated_service_account_item};
use crate::cmd::admin_handlers_users::service_policy::{add_expiration_to_cond_values, can_manage_root_credentials, has_active_session_policy};
use crate::cmd::admin_handlers_users::failable::Failable;
use crate::cmd::admin_handlers_users::service_account_call::ServiceAccountCall;

impl AdminAPIHandlers {
/// Reads and authorizes the request that creates a service account (for the LDAP variant of the API too).
    pub(crate) async fn read_service_account_call(&self, call: &mut AdminCall, ldap: bool) -> Failable<ServiceAccountCall> {
        let (credentials, owner) = call.signed().await?;
        let mut create_req = self.read_create_request(call).await?;
        // If the request did not set a TargetUser, the service account is created for the request sender.
        let target_user = Some(create_req.target_user.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| credentials.access_key.clone());
        let description = Some(create_req.description.clone()).filter(|text| !text.is_empty()).unwrap_or_else(|| create_req.comment.clone());
        self.authorize_create(call, (&credentials, owner), (&create_req, &target_user), ldap).await?;
        let options = NewServiceAccountOpts {
            access_key: create_req.access_key.clone(),
            secret_key: create_req.secret_key.clone(),
            name: create_req.name.clone(),
            description,
            expiration: create_req.expiration,
            claims: serde_json::Map::new(),
            session_policy: self.create_session_policy(call, &mut create_req)?,
            ..Default::default()
        };
        Ok(ServiceAccountCall { cred: credentials, opts: options, create_req, target_user })
    }

/// The decoded and checked request body.
    pub(super) async fn read_create_request(&self, call: &mut AdminCall) -> Failable<admin_types::AddServiceAccountReq> {
        let mut create_req: admin_types::AddServiceAccountReq = call.json_body(MAX_E_CONFIG_JSON_SIZE).await?;
        if let Some(exp) = create_req.expiration
            && !exp.is_zero()
        {
            // truncate expiration at the second.
            create_req.expiration = Some(exp.truncate(std::time::Duration::from_secs(1)));
        }
        // The access key cannot have space characters beginning and end of the string. The validation would happen client side
        // as well, so only a generic error message is sent.
        if has_space_be(&create_req.access_key) || create_req.ensure_valid().is_err() {
            return Err(call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT));
        }
        Ok(create_req)
    }

/// Creating an access key for another user needs the action, for oneself only no explicit deny.
    pub(super) async fn authorize_create(&self, call: &AdminCall, caller: (&auth::Credentials, bool), target: (&admin_types::AddServiceAccountReq, &str), ldap: bool) -> Failable<()> {
        let (cred, owner) = caller;
        let (create_req, target_user) = target;
        let mut args = call.args(cred, owner, policy::CREATE_SERVICE_ACCOUNT_ADMIN_ACTION);
        call.or_fail(add_expiration_to_cond_values(&create_req.expiration, &mut args.condition_values))?;
        args.deny_only = target_user == cred.access_key || target_user == cred.parent_user;
        if ldap && !args.deny_only {
            let res = self.app.iam.iam_sys.ldap_config().read().get_validated_dn_for_username(target_user).ok().flatten();
            args.deny_only = res.is_some_and(|res| res.norm_dn == cred.parent_user);
        }
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let derived_own = (target_user == cred.access_key || target_user == cred.parent_user) && !cred.parent_user.is_empty();
        let effective_target = if derived_own { &cred.parent_user } else { target_user };
        let root_target = *effective_target == self.app.iam.active_cred.read().access_key && !can_manage_root_credentials(&self.app.iam, cred);
        if self.app.iam.authz_plugin().is_none() && (has_active_session_policy(cred) || root_target) {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        Ok(())
    }

/// The session policy of the request, none when it is absent, null or without a statement (inheritance, also for expiring
    /// keys: the replication request is normalized as well as the local credential).
    pub(super) fn create_session_policy(&self, call: &AdminCall, create_req: &mut admin_types::AddServiceAccountReq) -> Failable<Option<policy::Policy>> {
        // A request without a policy, or with a JSON null for one, has no policy: the account inherits that of its user.
        if create_req.policy.is_empty() {
            return Ok(None);
        }
        let parsed = call.or_fail(parse_session_policy_strict_bytes(&create_req.policy))?;
        if parsed.is_blank() {
            create_req.policy = Vec::new();
            return Ok(None);
        }
        Ok(Some(parsed))
    }

// AddServiceAccount - PUT /api/v1/service-accounts
    pub(crate) async fn add_service_account(&self, mut call: AdminCall) -> AdminResult {
        let ServiceAccountCall { cred, mut opts, create_req, mut target_user } = self.read_service_account_call(&mut call, false).await?;
        if create_req.access_key == self.app.iam.active_cred.read().access_key {
            return Err(call.fail(ERR_ADD_USER_INVALID_ARGUMENT));
        }
        let target_groups = self.service_account_target(&call, &cred, &mut opts, &mut target_user).await?;
        let (new_cred, updated_at) = call.or_fail(self.app.iam.iam_sys.new_service_account(&call.ctx, &target_user, target_groups, opts.clone()).await)?;
        // Call hook for cluster-replication if the service account is not for a root user.
        if new_cred.parent_user != self.app.iam.active_cred.read().access_key {
            call.iam_hook(new_service_account_item(&new_cred, &opts, &create_req, updated_at)).await;
        }
        call.ok_json(&add_service_account_resp(&new_cred))
    }

/// Settles the user the account is for and the groups of that user, with the claims the account carries.
    pub(crate) async fn service_account_target(&self, call: &AdminCall, cred: &auth::Credentials, options: &mut NewServiceAccountOpts, target_user: &mut String) -> Failable<Vec<String>> {
        if self.app.iam.iam_sys.get_users_sys_type() == SRV_USERS_SYS_TYPE && *target_user != cred.access_key {
            self.require_parent_user(call, target_user).await?;
        }
        // The request sender may act through a service account or an STS account: then the parent is who the account is for.
        if *target_user == cred.access_key || *target_user == parent_or_self(cred) {
            return Ok(self.own_service_account(cred, options, target_user));
        }
        if self.app.iam.iam_sys.ldap_config().read().enabled() {
            return self.ldap_service_account(call, options, target_user).await;
        }
        Ok(Vec::new())
    }

/// For the internal IDP the parent of the account must exist: a regular user or the root account.
    pub(super) async fn require_parent_user(&self, call: &AdminCall, target_user: &str) -> Failable<()> {
        // (the root user is known to the IAM as well)
        let (_, is_known) = self.app.iam.iam_sys.get_user(&call.ctx, target_user).await;
        if is_known {
            return Ok(());
        }
        let mut api_err = to_admin_api_err(&call.ctx, Error::new(IamError::NoSuchUser));
        api_err.description = format!("Specified target user {target_user} does not exist");
        Err(call.fail_api(api_err))
    }

/// The account is for the request sender: a real user, not derived credentials.
    pub(crate) fn own_service_account(&self, cred: &auth::Credentials, options: &mut NewServiceAccountOpts, target_user: &mut String) -> Vec<String> {
        if cred.is_service_account() || cred.is_temp() {
            *target_user = cred.parent_user.clone();
        }
        // In case of LDAP/OIDC the claims associate the credential with the LDAP/OIDC user properly. The new credential's
        // policy comes from the request, not the caller.
        for (k, value) in &cred.claims {
            if k == EXP_CLAIM || k == policy::SESSION_POLICY_NAME || *k == *SESSION_POLICY_NAME_EXTRACTED || *k == iam_policy_claim_name_sa() {
                continue;
            }
            options.claims.insert(k.clone(), value.clone());
        }
        cred.groups.clone()
    }

/// With LDAP the target user resolves to a DN, and the account carries the groups and attributes of that user.
    pub(super) async fn ldap_service_account(&self, call: &AdminCall, options: &mut NewServiceAccountOpts, target_user: &mut String) -> Failable<Vec<String>> {
        options.claims.insert(LDAP_USER_N.to_string(), target_user.clone().into()); // simple username
        let lookup_user = target_user.clone();
        let ldap_config: &'static _ = self.app.iam.iam_sys.ldap_config();
        let (lookup_result, groups) = call.or_fail(ldap_off_runtime(ldap_config, move |ldap| ldap.lookup_user_dn(&lookup_user)).await)?;
        let lookup_result: xldap::DNSearchResult = lookup_result;
        *target_user = lookup_result.norm_dn.clone();
        options.claims.insert(LDAP_USER.to_string(), target_user.clone().into()); // username DN
        options.claims.insert(LDAP_ACTUAL_USER.to_string(), lookup_result.actual_dn.clone().into());
        // Add LDAP attributes that were looked up into the claims.
        for (attrib_key, attrib_value) in &lookup_result.attributes {
            options.claims.insert(format!("{LDAP_ATTRIB_PREFIX}{attrib_key}"), attrib_value.clone().into());
        }
        Ok(groups)
    }

// UpdateServiceAccount - POST /api/v1/service-accounts/{accessKey}
    pub async fn update_service_account(&self, mut call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let access_key = call.var("accessKey");
        let (svc_account, _) = call.or_fail(self.app.iam.iam_sys.get_service_account(&call.ctx, &access_key).await)?;
        let update_req = self.read_update_request(&mut call).await?;
        self.authorize_update(&call, (&credentials, owner), &svc_account, &update_req).await?;
        let options = self.update_options(&call, &update_req, &svc_account)?;
        let updated_at = call.or_fail(self.app.iam.iam_sys.update_service_account(&call.ctx, &access_key, options).await)?;
        // Call site replication hook - non-root user accounts are replicated. The hook sends the account as it is stored after
        // this edit, not the fields the request changed (see replicationItem).
        if svc_account.parent_user != self.app.iam.active_cred.read().access_key {
            call.iam_hook(updated_service_account_item(&access_key, updated_at)).await;
        }
        call.ok()
    }

/// The decoded and validated update request.
    pub(super) async fn read_update_request(&self, call: &mut AdminCall) -> Failable<admin_types::UpdateServiceAccountReq> {
        let update_req: admin_types::UpdateServiceAccountReq = call.json_body(MAX_E_CONFIG_JSON_SIZE).await?;
        // Since this validation would happen client side as well, only a generic error message is sent.
        update_req.ensure_valid().map_err(|_| call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT))?;
        Ok(update_req)
    }

/// Updating requires the update action. Under built-in IAM, session-limited callers cannot update credentials, and only
    /// unrestricted root credentials can manage root's service accounts. A user updating their own access keys is blocked
    /// pending a re-design (they can delete and re-create them).
    pub(super) async fn authorize_update(&self, call: &AdminCall, caller: (&auth::Credentials, bool), svc_account: &auth::Credentials, update_req: &admin_types::UpdateServiceAccountReq) -> Failable<()> {
        let (cred, owner) = caller;
        let mut args = call.args(cred, owner, policy::UPDATE_SERVICE_ACCOUNT_ADMIN_ACTION);
        call.or_fail(add_expiration_to_cond_values(&update_req.new_expiration, &mut args.condition_values))?;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let root_account = svc_account.parent_user == self.app.iam.active_cred.read().access_key && !can_manage_root_credentials(&self.app.iam, cred);
        if self.app.iam.authz_plugin().is_none() && (has_active_session_policy(cred) || root_account) {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        Ok(())
    }

/// A request without a policy, or with a JSON null for one, keeps the policy the account has. An empty policy document is
    /// passed on as such: it is the request to remove the embedded policy.
    pub(super) fn update_options(&self, call: &AdminCall, update_req: &admin_types::UpdateServiceAccountReq, svc_account: &auth::Credentials) -> Failable<UpdateServiceAccountOpts> {
        let sp = if update_req.new_policy.is_empty() { None } else { Some(call.or_fail(parse_session_policy_strict_bytes(&update_req.new_policy))?) };
        Ok(UpdateServiceAccountOpts {
            secret_key: update_req.new_secret_key.clone(),
            status: update_req.new_status.clone(),
            name: update_req.new_name.clone(),
            description: update_req.new_description.clone(),
            expiration: update_req.new_expiration,
            session_policy: sp,
            // The edit applies to the stored account only while it still has the parent the checks above authorized.
            parent_user: svc_account.parent_user.clone(),
            ..Default::default()
        })
    }
}
