use crate::cmd::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::admin_types;
use crate::pkg::policy;
use crate::cmd::admin_handlers_users::item_account::{policy_mapping_item, read_policy_body};
use crate::cmd::admin_handlers_users::service_policy::set_req_info_policy_name;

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
        let missing = iam.iam_sys.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() && !iam.iam_sys.get_user(&call.ctx, entity_name).await.1;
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
}
