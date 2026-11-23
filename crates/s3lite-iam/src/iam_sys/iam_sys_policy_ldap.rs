use crate::*;
use crate::prelude::*;
use s3lite_types::reloc::iam::{
    IAMUserType, REG_USER, STS_USER,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::log_peer_failures;
use crate::iam_sys::policy_mapping_change::PolicyMappingChange;

impl IAMSys {
    // ListGroups - lists groups.
    pub async fn list_groups(&self, ctx: &Ctx) -> Result<Vec<String>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        self.store().list_groups(ctx).await
    }

    // PolicyDBSet - sets a policy for a user or group in the PolicyDB. This does
    // not validate if the user/group exists - that is the responsibility of the
    // caller.
    pub async fn policy_db_set(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, policy: &str) -> Result<Timestamp> {
        self.initialized_store()?;

        let updated_at = self.store().policy_db_set(ctx, key, policy).await?;

        self.notify_policy_mapping(ctx, key.name, key.user_type, key.is_group).await;

        Ok(updated_at)
    }

    // Notify all other s3.lite peers to reload policy
    pub(super) async fn notify_policy_mapping(&self, ctx: &Ctx, name: &str, user_type: IAMUserType, is_group: bool) {
        if !self.has_watcher() {
            log_peer_failures(ctx, &self.auth.notification_sys().load_policy_mapping(ctx, name, user_type, is_group).await);
        }
    }

    // PolicyDBUpdateBuiltin - adds or removes policies from a user or a group
    // verified to be an internal IDP user.
    pub async fn policy_db_update_builtin(&self, ctx: &Ctx, is_attach: bool,
        request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.initialized_store()?;

        let is_group = request.user.is_empty();
        let user_or_group = if is_group { request.group.clone() } else { request.user.clone() };

        if is_group {
            self.get_group_description(&user_or_group).await?;
        } else {
            self.validate_builtin_user_for_policy(ctx, &user_or_group).await?;
        }

        let (updated_at, added_or_removed, effective_policies) = self.store().policy_db_update(ctx, MappedPolicyKey { name: &user_or_group, user_type: REG_USER, is_group }, request.policies.clone(), is_attach).await?;

        self.publish_policy_mapping(ctx, PolicyMappingChange { name: &user_or_group, user_type: REG_USER, is_group, updated_at, effective_policies: &effective_policies }).await;

        Ok((updated_at, added_or_removed, effective_policies))
    }

    // A policy can be attached to a regular user that exists; not to a temporary user nor to root.
    pub(super) async fn validate_builtin_user_for_policy(&self, ctx: &Ctx, user: &str) -> Result<()> {
        let is_temp = match self.is_temp_user(user) {
            Ok((is_temp, _)) => is_temp,
            Err(error) if error.to_string() == IamError::NoSuchUser.to_string() => false,
            Err(error) => return Err(error),
        };
        if is_temp {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        // When the user is root credential you are not allowed to
        // add policies for root user.
        if user == self.auth.active_cred().read().access_key {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        // Validate that user exists.
        let (_, user_exists) = self.get_user(ctx, user).await;
        if !user_exists {
            return Err(IamError::NoSuchUser.into());
        }
        Ok(())
    }

    // PolicyDBUpdateLDAP - adds or removes policies from a user or a group verified
    // to be in the LDAP directory.
    pub async fn policy_db_update_ldap(&self, ctx: &Ctx, is_attach: bool,
        request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.initialized_store()?;

        let is_group = request.user.is_empty();
        let dn = if is_group { self.ldap_group_dn(ctx, &request.group, is_attach)? } else { self.ldap_user_dn(ctx, &request.user, is_attach)? };

        // Backward compatibility in detaching non-normalized DNs.
        if !is_attach {
            let old_dn = if is_group { request.group.clone() } else { request.user.clone() };
            if old_dn != dn {
                let _ = self.store().policy_db_update(ctx, MappedPolicyKey { name: &old_dn, user_type: STS_USER, is_group }, request.policies.clone(), is_attach).await;
            }
        }

        let user_type = STS_USER;
        let (updated_at, added_or_removed, effective_policies) = self.store().policy_db_update(
            ctx, MappedPolicyKey { name: &dn, user_type, is_group }, request.policies.clone(), is_attach).await?;

        self.publish_policy_mapping(ctx, PolicyMappingChange { name: &dn, user_type, is_group, updated_at, effective_policies: &effective_policies }).await;

        Ok((updated_at, added_or_removed, effective_policies))
    }

    // The normalized DN of the user a policy is attached to or detached from.
    pub(super) fn ldap_user_dn(&self, ctx: &Ctx, user: &str, is_attach: bool) -> Result<String> {
        let validated = match self.ldap_config.read().get_validated_dn_for_username(user) {
            Ok(validated) => validated,
            Err(error) => {
                iam_log_if(ctx, Some(&error), &[]);
                return Err(error);
            }
        };
        match validated {
            Some(found) => Ok(found.norm_dn),
            // dn not found - still attempt to detach if provided user is a DN.
            None if !is_attach && self.ldap_config.read().is_ldap_user_dn(user) => Ok(self.ldap_config.read().quick_normalize_dn(user)),
            None => Err(IamError::NoSuchUser.into()),
        }
    }

    // The normalized DN of the group a policy is attached to or detached from.
    pub(super) fn ldap_group_dn(&self, ctx: &Ctx, group: &str, is_attach: bool) -> Result<String> {
        let (validated, under_base_dn) = match self.ldap_config.read().get_validated_group_dn(None, group) {
            Ok(validated) => validated,
            Err(error) => {
                iam_log_if(ctx, Some(&error), &[]);
                return Err(error);
            }
        };
        match validated {
            // We use the group DN returned by the LDAP server (this may not
            // equal the input group name, but we assume it is canonical).
            Some(found) if under_base_dn => Ok(found.norm_dn),
            _ if !is_attach => Ok(self.ldap_config.read().quick_normalize_dn(group)),
            _ => Err(IamError::NoSuchGroup.into()),
        }
    }

    // Tells the peers and the replication peers of a policy mapping change.
    pub(super) async fn publish_policy_mapping(&self, ctx: &Ctx, change: PolicyMappingChange<'_>) {
        self.notify_policy_mapping(ctx, change.name, change.user_type, change.is_group).await;

        let hook_result = self.auth.site_replication_sys().iam_change_hook(admin_types::SRIAMItem {
            type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.into(),
            policy_mapping: Some(admin_types::SRPolicyMapping {
                user_or_group: change.name.to_string(),
                user_type: change.user_type as i32,
                is_group: change.is_group,
                policy: change.effective_policies.join(","),
                ..Default::default()
            }),
            updated_at: change.updated_at,
            ..Default::default()
        }).await;
        repl_log_if(ctx, hook_result.err().as_ref(), &[]);
    }

    // PolicyDBGet - gets policy set on a user or group. If a list of groups is
    // given, policies associated with them are included as well.
    pub async fn policy_db_get(&self, name: &str, groups: &[String]) -> Result<Vec<String>> {
        self.initialized_store()?.policy_db_get(name, groups).await
    }
}
