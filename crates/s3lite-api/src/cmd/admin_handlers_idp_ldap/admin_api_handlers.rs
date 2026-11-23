use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, parent_or_self};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;
use crate::cmd::admin_handlers_idp_ldap::failable::Failable;
use crate::cmd::admin_handlers_idp_ldap::service_key::{ldap_list_kinds, service_key_info};

impl AdminAPIHandlers {
// ListLDAPPolicyMappingEntities lists users/groups mapped to given/all policies.
    //
    // GET /api/v1/ldap/policy-mappings?[query-params]
    //
    // Query params (all repeatable): `user`, `group` and `policy` select what to query for; without any, the mappings of
    // all policies are returned.
    pub(crate) async fn list_ldap_policy_mapping_entities(&self, call: AdminCall) -> AdminResult {
        call.auth([policy::LIST_GROUPS_ADMIN_ACTION, policy::LIST_USERS_ADMIN_ACTION, policy::LIST_USER_POLICIES_ADMIN_ACTION]).await?;
        let query = admin_types::PolicyEntitiesQuery {
            users: call.request.form_values("user"),
            groups: call.request.form_values("group"),
            policy: call.request.form_values("policy"),
            ..Default::default()
        };
        let res = call.or_fail(self.app.iam.iam_sys.query_ldap_policy_entities(&call.ctx, query).await)?;
        call.ok_json(&res)
    }

// AttachDetachPolicyLDAP attaches or detaches policies from an LDAP entity (user or group).
    //
    // POST /api/v1/ldap/policy-mappings/{operation}
    pub(crate) async fn attach_detach_policy_ldap(&self, mut call: AdminCall) -> AdminResult {
        call.auth(policy::UPDATE_POLICY_ASSOCIATION_ACTION).await?;
        // fail if ldap is not enabled
        if !self.app.iam.iam_sys.ldap_config().read().enabled() {
            return Err(call.fail(ERR_ADMIN_LDAP_NOT_ENABLED));
        }
        let is_attach = is_attach_operation(&call)?;
        let par: admin_types::PolicyAssociationReq = call.json_body(MAX_E_CONFIG_JSON_SIZE).await?;
        par.is_valid().map_err(|_| call.fail(ERR_ADMIN_CONFIG_BAD_JSON))?;
        let (updated_at, added_or_removed, _) = call.or_fail(self.app.iam.iam_sys.policy_db_update_ldap(&call.ctx, is_attach, par).await)?;
        call.ok_json(&policy_association_resp(is_attach, updated_at, added_or_removed))
    }

// AddServiceAccountLDAP adds a new service account for provided LDAP username or DN
    //
    // PUT /api/v1/ldap/service-accounts
    pub(crate) async fn add_service_account_ldap(&self, mut call: AdminCall) -> AdminResult {
        let ServiceAccountCall { cred, mut opts, create_req, mut target_user } = self.read_service_account_call(&mut call, true).await?;
        // fail if ldap is not enabled
        if !self.app.iam.iam_sys.ldap_config().read().enabled() {
            return Err(call.fail(ERR_ADMIN_LDAP_NOT_ENABLED));
        }
        // Check if we are creating svc account for request sender.
        let target_groups = if target_user == cred.access_key || target_user == parent_or_self(&cred) {
            self.ldap_self_target(&call, &cred, &mut target_user, &mut opts)?
        } else {
            self.ldap_other_target(&call, &mut target_user, &mut opts).await?
        };
        let (new_cred, updated_at) = call.or_fail(self.app.iam.iam_sys.new_service_account(&call.ctx, &target_user, target_groups, opts.clone()).await)?;
        // The account is for an LDAP user (the root user is none), so the cluster-replication hook tells of it.
        call.iam_hook(new_service_account_item(&new_cred, &opts, &create_req, updated_at)).await;
        call.ok_json(&add_service_account_resp(&new_cred))
    }

/// The service account is for the requestor itself, which must be a real user (not a derived credential) that exists
    /// on the LDAP server.
    fn ldap_self_target(&self, call: &AdminCall, cred: &auth::Credentials, target_user: &mut String, options: &mut NewServiceAccountOpts) -> std::result::Result<Vec<String>, AdminErr> {
        let groups = self.own_service_account(cred, options, target_user);
        // Deny if the target user is not LDAP
        let found = call.or_fail(self.app.iam.iam_sys.ldap_config().read().get_validated_dn_for_username(target_user))?;
        if found.is_none() {
            let error = anyhow!("Specified user does not exist on LDAP server");
            return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_ADMIN_NO_SUCH_USER, Some(&error))));
        }
        Ok(groups)
    }

/// The service account is for another user: the user must be a valid LDAP user (given by its login name, not a DN) with
    /// a policy applied to it or its groups. The target becomes its DN, the claims carry what the LDAP server knows of it.
    async fn ldap_other_target(&self, call: &AdminCall, target_user: &mut String, options: &mut NewServiceAccountOpts) -> std::result::Result<Vec<String>, AdminErr> {
        let is_dn = self.app.iam.iam_sys.ldap_config().read().parses_as_dn(target_user);
        options.claims.insert(LDAP_USER_N.to_string(), target_user.clone().into()); // simple username
        let lookup_user = target_user.clone();
        let ldap_config: &'static _ = self.app.iam.iam_sys.ldap_config();
        let (lookup_result, target_groups) = match ldap_off_runtime(ldap_config, move |call| call.lookup_user_dn(&lookup_user)).await {
            Ok(found) => found,
            // if not found, check if DN: warn user that DNs are not allowed
            Err(error) if error.to_string().to_lowercase().contains("user dn not found for:") => {
                let code = if is_dn { ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME } else { ERR_ADMIN_NO_SUCH_USER };
                return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(code, Some(&error))));
            }
            Err(error) => return Err(call.fail_err(&error)),
        };
        *target_user = lookup_result.norm_dn.clone();
        options.claims.insert(LDAP_USER.to_string(), target_user.clone().into()); // DN
        options.claims.insert(LDAP_ACTUAL_USER.to_string(), lookup_result.actual_dn.clone().into());

        // Check if this user or their groups have a policy applied.
        let ldap_policies = call.or_fail(self.app.iam.iam_sys.policy_db_get(target_user, &target_groups).await)?;
        if ldap_policies.is_empty() {
            let error = anyhow!("No policy set for user `{}` or any of their groups: `{}`", options.claims[LDAP_ACTUAL_USER], target_groups.join("`,`"));
            return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_ADMIN_NO_SUCH_USER, Some(&error))));
        }
        // Add LDAP attributes that were looked up into the claims.
        for (attrib_key, attrib_value) in &lookup_result.attributes {
            options.claims.insert(format!("{LDAP_ATTRIB_PREFIX}{attrib_key}"), attrib_value.clone().into());
        }
        Ok(target_groups)
    }
}

impl AdminAPIHandlers {
// ListAccessKeysLDAP - GET /api/v1/ldap/access-keys?userDN=...[&listType=sts-only|svcacc-only]
    pub(crate) async fn list_access_keys_ldap(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        // If listing is requested for a specific user (who is not the request sender), the action must be allowed; for the
        // request sender only an explicit deny stops it.
        let user_dn = call.form("userDN");
        let self_only = user_dn.is_empty() || user_dn == credentials.parent_user;
        let mut args = call.args(&credentials, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = self_only;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let user_dn = if self_only { parent_or_self(&credentials).to_string() } else { user_dn };
        let Some(dn_result) = call.or_fail(self.app.iam.iam_sys.ldap_config().read().get_validated_dn_for_username(&user_dn))? else {
            return Err(call.fail_err(&Error::new(IamError::NoSuchUser)));
        };
        let keys = self.ldap_access_keys(&call, &dn_result.norm_dn, ldap_list_kinds(&call.form("listType"))).await?;
        call.ok_json(&keys)
    }

// ListAccessKeysLDAPBulk - GET /api/v1/ldap/access-keys?listType=...[&userDNs=...&userDNs=...|&all=true]
    pub(crate) async fn list_access_keys_ldap_bulk(&self, call: AdminCall) -> AdminResult {
        let (credentials, owner) = call.signed().await?;
        let (is_all, dn_list) = self.ldap_bulk_requested(&call, &credentials, owner).await?;
        let users = self.ldap_bulk_users(&call, is_all, dn_list).await?;
        let kinds = access_key_list_kinds(&call.form("listType")).ok_or_else(|| call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid list type")))))?;
        let mut access_key_map: HashMap<String, admin_types::ListAccessKeysLDAPResp> = HashMap::new();
        for internal_dn in users {
            let keys = self.ldap_access_keys(&call, &internal_dn, kinds).await?;
            // for one kind only, a user without a key of it is left out
            if (kinds == (true, false) && keys.sts_keys.is_empty()) || (kinds == (false, true) && keys.service_accounts.is_empty()) {
                continue;
            }
            let external_dn = self.app.iam.iam_sys.ldap_config().read().decode_dn(&internal_dn);
            access_key_map.insert(external_dn, keys);
        }
        call.ok_json(&access_key_map)
    }

/// Whether the request asks for all users, and the user DNs it names (the caller alone without any), after the checks of
    /// what the caller may list.
    async fn ldap_bulk_requested(&self, call: &AdminCall, cred: &auth::Credentials, owner: bool) -> Failable<(bool, Vec<String>)> {
        let mut dn_list = call.request.form_values("userDNs");
        let is_all = call.form("all") == "true";
        // This should be checked on client side, so return generic error
        if is_all && !dn_list.is_empty() {
            return Err(call.fail(ERR_INVALID_REQUEST));
        }
        let mut self_only = !is_all && dn_list.is_empty();
        if is_all {
            // Empty DN list and not self, list access keys for all users
            if !call.is_allowed(call.args(cred, owner, policy::LIST_USERS_ADMIN_ACTION)).await {
                return Err(call.fail(ERR_ACCESS_DENIED));
            }
        } else if let [dn] = dn_list.as_slice() {
            let found = self.app.iam.iam_sys.ldap_config().read().get_validated_dn_for_username(dn).ok().flatten();
            self_only = *dn == cred.parent_user || found.is_some_and(|found| found.norm_dn == cred.parent_user);
        }
        let mut args = call.args(cred, owner, policy::LIST_SERVICE_ACCOUNTS_ADMIN_ACTION);
        args.deny_only = self_only;
        if !call.is_allowed(args).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        if self_only && dn_list.is_empty() {
            dn_list.push(parent_or_self(cred).to_string());
        }
        Ok((is_all, dn_list))
    }

/// The normalized DNs of the users to list: all LDAP users with a policy, or those of the request that exist.
    async fn ldap_bulk_users(&self, call: &AdminCall, is_all: bool, dn_list: Vec<String>) -> Failable<Vec<String>> {
        let iam = &self.app.iam.iam_sys;
        if is_all {
            return Ok(call.or_fail(iam.list_ldap_users(&call.ctx).await)?.into_keys().collect());
        }
        let mut users = Vec::new();
        for dn in dn_list {
            let found = call.or_fail(iam.ldap_config().read().get_validated_dn_for_username(&dn))?;
            users.extend(found.map(|found| found.norm_dn.clone()));
        }
        Ok(users)
    }

/// The STS keys and the service accounts of one LDAP user (by its normalized DN) of the kinds asked.
    async fn ldap_access_keys(&self, call: &AdminCall, dn: &str, kinds: (bool, bool)) -> Failable<admin_types::ListAccessKeysLDAPResp> {
        let (list_sts_keys, list_service_accounts) = kinds;
        let iam = &self.app.iam.iam_sys;
        let mut keys = admin_types::ListAccessKeysLDAPResp::default();
        if list_sts_keys {
            keys.sts_keys = call.or_fail(iam.list_sts_accounts(&call.ctx, dn).await)?.iter().map(access_key_info).collect();
        }
        if list_service_accounts {
            keys.service_accounts = call.or_fail(iam.list_service_accounts(&call.ctx, dn).await)?.iter().map(service_key_info).collect();
        }
        Ok(keys)
    }
}
