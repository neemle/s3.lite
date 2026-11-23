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
use crate::cmd::admin_handlers_users::item_account::{access_key_info, infer_token_revoke_type, is_attach_operation, policy_association_resp, policy_mapping_item, read_policy_body};
use crate::cmd::admin_handlers_users::service_policy::{can_manage_root_credentials, fail_with, is_allowed_service_account_action, policy_indented, set_req_info_policy_name};

impl AdminAPIHandlers {
// RemoveCannedPolicy - DELETE /api/v1/policies/{name}
    pub(crate) async fn remove_canned_policy(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::DELETE_POLICY_ADMIN_ACTION).await?;
        let policy_name = call.var("name");
        set_req_info_policy_name(&call.ctx, &policy_name);

        self.app.iam.iam_sys.delete_policy(&call.ctx, &policy_name, true).await.map_err(|error| call.fail_err(&error))?;

        // Call cluster-replication policy creation hook to replicate policy deletion to
        // other s3.lite clusters.
        repl_log_if(
            &call.ctx,
            self.app.repl.site_replication_sys.iam_change_hook(
                admin_types::SRIAMItem {
                    type_: admin_types::SRIAM_ITEM_POLICY.to_string(),
                    name: policy_name.clone(),
                    updated_at: utc_now(),
                    ..Default::default()
                },
            ).await, &[],
        );
        call.ok()
    }

// AddCannedPolicy - PUT /api/v1/policies/{name}
    pub(crate) async fn add_canned_policy(&self, mut call: AdminCall) -> AdminResult {
        call.auth(policy::CREATE_POLICY_ADMIN_ACTION).await?;
        let policy_name = call.var("name");
        // Policy has space characters in begin and end reject such inputs.
        if has_space_be(&policy_name) {
            return Err(call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT));
        }
        set_req_info_policy_name(&call.ctx, &policy_name);
        // Reject policy names with commas.
        if policy_name.contains(",") {
            return Err(call.fail(ERR_POLICY_INVALID_NAME));
        }
        let iam_policy_bytes = read_policy_body(&mut call).await?;
        let iam_policy = parse_policy_strict_bytes(&iam_policy_bytes).map_err(|error| call.fail_err(&error))?;
        // Version in policy must not be empty
        if iam_policy.version == "" {
            return Err(call.fail(ERR_POLICY_INVALID_VERSION));
        }
        let updated_at = self.app.iam.iam_sys.set_policy(&call.ctx, &policy_name, iam_policy.clone()).await.map_err(|error| call.fail_err(&error))?;

        // Call cluster-replication policy creation hook to replicate policy to
        // other s3.lite clusters.
        repl_log_if(
            &call.ctx,
            self.app.repl.site_replication_sys.iam_change_hook(
                admin_types::SRIAMItem {
                    type_: admin_types::SRIAM_ITEM_POLICY.to_string(),
                    name: policy_name.clone(),
                    policy: iam_policy_bytes.clone(),
                    updated_at: updated_at,
                    ..Default::default()
                },
            ).await, &[],
        );
        call.ok()
    }

// SetPolicyForUserOrGroup - sets a policy on a user or a group.
    //
    // PUT /api/v1/policy-mappings?policyName=xxx&userOrGroup=xxx&isGroup=true|false
    pub(crate) async fn set_policy_for_user_or_group(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::ATTACH_POLICY_ADMIN_ACTION).await?;
        let policy_name = call.form("policyName");
        let mut entity_name = call.form("userOrGroup");
        let is_group = call.form("isGroup") == "true";
        set_req_info_policy_name(&call.ctx, &policy_name);

        self.check_policy_target(&call, &entity_name, is_group).await?;
        let mut user_type = REG_USER;
        if self.app.iam.iam_sys.get_users_sys_type() == LDAP_USERS_SYS_TYPE {
            user_type = STS_USER;
            // Validate that the user or group exists in LDAP and use the normalized
            // form of the entityName (which will be an LDAP DN).
            entity_name = self.validated_ldap_entity(&call, &entity_name, is_group)?;
        }

        let updated_at = self.app.iam.iam_sys.policy_db_set(&call.ctx, MappedPolicyKey { name: &entity_name, user_type, is_group }, &policy_name).await.map_err(|error| call.fail_err(&error))?;

        let item = policy_mapping_item((&entity_name, is_group), (&policy_name, user_type), updated_at);
        repl_log_if(&call.ctx, self.app.repl.site_replication_sys.iam_change_hook(item).await, &[]);
        call.ok()
    }

/// Checks that a policy may be set on the user or group: not on a temporary user or the root credential, and the
    /// user (built-in users) or the group exists.
    pub(super) async fn check_policy_target(&self, call: &AdminCall, entity_name: &str, is_group: bool) -> std::result::Result<(), AdminErr> {
        let iam = &self.app.iam;
        if is_group {
            // Validate that the group exists.
            return iam.iam_sys.get_group_description(entity_name).await.map(|_| ()).map_err(|err| call.fail_err(&err));
        }
        let is_temp = match iam.iam_sys.is_temp_user(entity_name) {
            Ok((ok, _)) => ok,
            Err(err) if err_eq!(err, IamError::NoSuchUser) => false,
            Err(err) => return Err(call.fail_err(&err)),
        };
        // When the user is root credential you are not allowed to add policies for root user.
        if is_temp || entity_name == iam.active_cred.read().access_key {
            return Err(call.fail_err(&anyhow::Error::new(IamError::IAMActionNotAllowed)));
        }
        // Validate that user exists.
        let missing = iam.iam_sys.get_users_sys_type() == SRV_USERS_SYS_TYPE && !iam.iam_sys.get_user(&call.ctx, entity_name).await.1;
        if missing { Err(call.fail_err(&anyhow::Error::new(IamError::NoSuchUser))) } else { Ok(()) }
    }

/// The normalized form (an LDAP DN) of a user or group that must exist in LDAP.
    pub(super) fn validated_ldap_entity(&self, call: &AdminCall, entity_name: &str, is_group: bool) -> std::result::Result<String, AdminErr> {
        let ldap = self.app.iam.iam_sys.ldap_config().read();
        let (found, missing) = if is_group {
            let res = ldap.get_validated_group_dn(None, entity_name);
            (res.map(|(dn, under_base_dn)| dn.filter(|_| under_base_dn)), IamError::NoSuchGroup)
        } else {
            (ldap.get_validated_dn_for_username(entity_name), IamError::NoSuchUser)
        };
        match found {
            Err(err) => {
                iam_log_if(&call.ctx, &err, &[]);
                Err(call.fail_err(&err))
            }
            Ok(None) => Err(call.fail_err(&anyhow::Error::new(missing))),
            Ok(Some(dn)) => Ok(dn.norm_dn.clone()),
        }
    }

// ListPolicyMappingEntities - GET /api/v1/policy-mappings?policy=xxx&user=xxx&group=xxx
    pub(crate) async fn list_policy_mapping_entities(&self, call: AdminCall) -> AdminResult {
        // Check authorization.
        call.auth([policy::LIST_GROUPS_ADMIN_ACTION, policy::LIST_USERS_ADMIN_ACTION, policy::LIST_USER_POLICIES_ADMIN_ACTION]).await?;
        // Validate API arguments.
        let query = admin_types::PolicyEntitiesQuery {
            users: call.request.form_values("user"),
            groups: call.request.form_values("group"),
            policy: call.request.form_values("policy"),
            ..Default::default()
        };
        // Query IAM
        let res = self.app.iam.iam_sys.query_policy_entities(&call.ctx, query).await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&res)
    }
}

impl AdminAPIHandlers {
// AttachDetachPolicyBuiltin - POST /api/v1/policy-mappings/{operation}
    pub(crate) async fn attach_detach_policy_builtin(&self, mut call: AdminCall) -> AdminResult {
        call.auth([policy::UPDATE_POLICY_ASSOCIATION_ACTION, policy::ATTACH_POLICY_ADMIN_ACTION]).await?;
        let is_attach = is_attach_operation(&call)?;
        let par: admin_types::PolicyAssociationReq = call.json_body(MAX_E_CONFIG_JSON_SIZE).await?;
        par.is_valid().map_err(fail_with(&call))?;

        let (updated_at, added_or_removed) = self.update_builtin_policies(&call, is_attach, par).await?;
        call.ok_json(&policy_association_resp(is_attach, updated_at, added_or_removed))
    }

/// Attaches or detaches the policies; the names that were added or removed are tagged on the audit entry.
    pub(super) async fn update_builtin_policies(&self, call: &AdminCall, is_attach: bool, par: admin_types::PolicyAssociationReq) -> std::result::Result<(Timestamp, Vec<String>), AdminErr> {
        let (updated_at, added_or_removed) = match self.app.iam.iam_sys.policy_db_update_builtin(&call.ctx, is_attach, par).await {
            Ok((updated_at, added_or_removed, _)) => (updated_at, added_or_removed),
            Err(err) if (err_eq!(err, IamError::NoSuchUser) || err_eq!(err, IamError::NoSuchGroup)) && self.app.iam.iam_sys.ldap_config().read().enabled() => {
                // When LDAP is enabled, warn user that they are using the wrong
                // API. FIXME: error can be no such group as well - fix IamError::NoSuchUserLDAPWarn
                return Err(call.fail_err(&anyhow::Error::new(IamError::NoSuchUserLDAPWarn)));
            }
            Err(err) => return Err(call.fail_err(&err)),
        };
        set_req_info_policy_name(&call.ctx, &added_or_removed.join(","));
        Ok((updated_at, added_or_removed))
    }

// RevokeTokens - DELETE /api/v1/tokens/{userProvider}
    pub async fn revoke_tokens(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let token_revoke_type = call.form("tokenRevokeType");
        let full_revoke = call.form("fullRevoke") == "true";
        let is_token_self_revoke = call.form("user") == "";
        let mut user = call.form("user");
        if !is_token_self_revoke {
            user = get_user_with_provider_with(&call.auth_ctx(), &call.ctx, &call.var("userProvider"), &user, false).await.map_err(|error| call.fail_err(&error))?;
        }
        if (user != "" && token_revoke_type == "" && !full_revoke) || (token_revoke_type != "" && full_revoke) {
            return Err(call.fail(ERR_INVALID_REQUEST));
        }
        let parent_user = if credentials.parent_user != "" { credentials.parent_user.clone() } else { credentials.access_key.clone() };
        let is_self_target = is_token_self_revoke || user == parent_user;
        self.check_revoke_allowed(&call, (&credentials, owner), is_self_target, if is_self_target { &parent_user } else { &user }).await?;
        if is_self_target {
            user = parent_user;
        }
        let token_revoke_type = infer_token_revoke_type(&call, &credentials, token_revoke_type, (is_token_self_revoke, full_revoke))?;
        self.app.iam.iam_sys.revoke_tokens(&call.ctx, &user, &token_revoke_type).await.map_err(|error| call.fail_err(&error))?;
        call.ok()
    }

/// Whether the caller may revoke the tokens of the target: the service account removal action (only the explicit
    /// denies for the caller itself), and the root credentials only for who manages them.
    pub(super) async fn check_revoke_allowed(&self, call: &AdminCall, who: (&auth::Credentials, bool), is_self_target: bool, target: &str) -> std::result::Result<(), AdminErr> {
        let (cred, owner) = who;
        let args = policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: policy::REMOVE_SERVICE_ACCOUNT_ADMIN_ACTION.into(),
            condition_values: get_condition_values(&self.app.iam, &call.head, "", cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            deny_only: is_self_target,
            ..Default::default()
        };
        let root_denied = self.app.iam.authz_plugin().is_none() && target == self.app.iam.active_cred.read().access_key && !can_manage_root_credentials(&self.app.iam, cred);
        if root_denied || !is_allowed_service_account_action(&self.app.iam, cred, args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        Ok(())
    }

// InfoAccessKey - GET /api/v1/access-keys/{accessKey}
    pub(crate) async fn info_access_key(&self, call: AdminCall) -> AdminResult {
        let (cred, owner) = call.signed().await?;
        let access_key = call.var("accessKey");
        let (user_identity, ok) = self.app.iam.iam_sys.get_user(&call.ctx, &access_key).await;
        let target_cred = user_identity.credentials.clone();
        let request_user = if cred.parent_user != "" { &cred.parent_user } else { &cred.access_key };
        let is_self = ok && target_cred.parent_user != "" && *request_user == target_cred.parent_user;
        let args = policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION.into(),
            condition_values: get_condition_values(&self.app.iam, &call.head, "", &cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            deny_only: is_self,
            ..Default::default()
        };
        if !is_allowed_service_account_action(&self.app.iam, &cred, args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        if !ok {
            return Err(call.fail(ERR_ADMIN_NO_SUCH_ACCESS_KEY));
        }
        let info_resp = self.access_key_info(&call, &access_key, &target_cred).await?;
        call.ok_json(&info_resp)
    }

/// What is known of the access key (a temporary credential or a service account): its policy, expiration and provider.
    pub(super) async fn access_key_info(&self, call: &AdminCall, access_key: &str, target_cred: &auth::Credentials) -> std::result::Result<admin_types::InfoAccessKeyResp, AdminErr> {
        let (user_type, session_policy) = self.access_key_session(&call.ctx, access_key, target_cred).await.map_err(|error| call.fail_err(&error))?;
        // if session policy is nil or empty, then it is implied policy
        let implied_policy = session_policy.as_ref().is_none_or(|sp| sp.version == "" && sp.statements.len() == 0);
        let svc_account_policy = match session_policy.filter(|_| !implied_policy) {
            Some(sp) => sp,
            None => self.parent_policy(call, target_cred).await?,
        };
        let policy_json = policy_indented(&svc_account_policy);
        let expiration = (!target_cred.expiration.is_zero() && target_cred.expiration != *TIME_SENTINEL).then(|| target_cred.expiration.clone());
        let user_provider = guess_user_provider(target_cred);
        let mut info_resp = admin_types::InfoAccessKeyResp {
            access_key: access_key.to_string(),
            info_service_account_resp: admin_types::InfoServiceAccountResp {
                parent_user: target_cred.parent_user.clone(),
                name: target_cred.name.clone(),
                description: target_cred.description.clone(),
                account_status: target_cred.status.clone(),
                implied_policy: implied_policy,
                policy: String::from_utf8_lossy(&policy_json).to_string(),
                expiration: expiration,
                ..Default::default()
            },
            user_type: user_type.to_string(),
            user_provider: user_provider.clone(),
            ..Default::default()
        };
        populate_provider_info_from_claims(&AuthCtx::of(self.app), &target_cred.claims, &user_provider, &mut info_resp);
        Ok(info_resp)
    }

/// The policy the access key inherits from its parent user and the groups of that.
    pub(super) async fn parent_policy(&self, call: &AdminCall, target_cred: &auth::Credentials) -> std::result::Result<policy::Policy, AdminErr> {
        let iam = &self.app.iam.iam_sys;
        let policies_names = iam.policy_db_get(&target_cred.parent_user, &target_cred.groups).await.map_err(|error| call.fail_err(&error))?;
        call.or_fail(iam.get_combined_policy(&policies_names).await)
    }

/// The type of the access key and its session policy; any other kind of credential is no access key.
    pub(super) async fn access_key_session(&self, ctx: &Ctx, access_key: &str, target: &auth::Credentials) -> Result<(&'static str, Option<policy::Policy>)> {
        let iam = &self.app.iam.iam_sys;
        if target.is_temp() {
            return iam.get_temporary_account(ctx, access_key).await.map(|(_, sp)| ("STS", sp));
        }
        if target.is_service_account() {
            return iam.get_service_account(ctx, access_key).await.map(|(_, sp)| ("Service Account", sp));
        }
        Err(anyhow::Error::new(IamError::NoSuchAccessKey))
    }
}
