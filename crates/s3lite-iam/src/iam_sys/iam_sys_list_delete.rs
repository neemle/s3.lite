use crate::*;
use crate::prelude::*;
use crate::internal::auth;
use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, REG_USER, STATUS_ENABLED,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::admin_types;
use std::collections::HashMap;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::log_peer_failures;

impl IAMSys {
    // DeleteUser - delete user (only for long-term users not STS users).
    pub async fn delete_user(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        self.initialized_store()?;

        let error = self.store().delete_user(ctx, access_key, REG_USER).await;
        let (retained, has_cleanup_err) = match &error {
            Ok(()) => (false, false),
            Err(failure) => match s3lite_errkit::find::<_, IamCommittedCleanupError>(failure) {
                Some(cleanup) => (cleanup.retained, true),
                None if s3lite_errkit::has(failure, &IamRevisionError::RevocationRetained) => (true, false),
                None => return error,
            },
        };
        // Publish the committed state even when dependent cleanup must be retried.
        if notify_peers && !self.has_watcher() {
            if retained {
                self.notify_for_user(ctx, access_key, false).await;
            } else {
                log_peer_failures(ctx, &self.auth.notification_sys().delete_user(ctx, access_key).await);
            }
        }
        if has_cleanup_err {
            return error;
        }
        Ok(())
    }

    // CurrentPolicies - returns comma separated policy string, from
    // an input policy after validating if there are any current
    // policies which exist on s3.lite corresponding to the input.
    pub async fn current_policies(&self, policy_name: &str) -> Result<String> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        let (policies, _) = self.store().merge_all_policies(policy_name).await?;
        Ok(policies)
    }

    pub async fn notify_for_user(&self, ctx: &Ctx, access_key: &str, is_temp: bool) {
        // Notify all other s3.lite peers to reload user.
        if !self.has_watcher() {
            log_peer_failures(ctx, &self.auth.notification_sys().load_user_by_access_key(ctx, access_key, is_temp).await);
        }
    }
}

impl IAMSys {
    // SetTempUser - set temporary user credentials, these credentials have an
    // expiry. The permissions for these STS credentials is determined in one of the
    // following ways:
    //
    // - RoleARN - if a role-arn is specified in the request, the STS credential's
    // policy is the role's policy.
    //
    // - inherited from parent - this is the case for AssumeRole API, where the
    // parent user is an actual real user with their own (permanent) credentials and
    // policy association.
    //
    // - inherited from "virtual" parent - this is the case for AssumeRoleWithLDAP
    // where the parent user is the DN of the actual LDAP user. The parent user
    // itself cannot login, but the policy associated with them determines the base
    // policy for the STS credential. The policy mapping can be updated by the
    // administrator.
    //
    // - from `Subject.CommonName` field from the STS request for
    // AssumeRoleWithCertificate. In this case, the policy for the STS credential
    // has the same name as the value of this field.
    //
    // - from special JWT claim from STS request for AssumeRoleWithOIDC API (when
    // not using RoleARN). The claim value can be a string or a list and refers to
    // the names of access policies.
    //
    // For all except the RoleARN case, the implementation is the same - the policy
    // for the STS credential is associated with a parent user. For the
    // AssumeRoleWithCertificate case, the "virtual" parent user is the value of the
    // `Subject.CommonName` field. For the OIDC (without RoleARN) case the "virtual"
    // parent is derived as a concatenation of the `sub` and `iss` fields. The
    // policies applicable to the STS credential are associated with this "virtual"
    // parent.
    //
    // When a policyName is given to this function, the policy association is
    // created and stored in the IAM store. Thus, it should NOT be given for the
    // role-arn case (because the role-to-policy mapping is separately stored
    // elsewhere), the AssumeRole case (because the parent user is real and their
    // policy is associated via policy-set API) and the AssumeRoleWithLDAP case
    // (because the policy association is made via policy-set API).
    pub async fn set_temp_user(&self, ctx: &Ctx, access_key: &str, cred: auth::Credentials, policy_name: &str) -> Result<Timestamp> {
        self.initialized_store()?;

        let mut policy_name = policy_name.to_string();
        if self.auth.authz_plugin().is_some() {
            // If OPA is set, we do not need to set a policy mapping.
            policy_name = String::new();
        }

        let updated_at = self.store().set_temp_user(ctx, access_key, cred.clone(), &policy_name).await?;

        self.notify_for_user(ctx, &cred.access_key, true).await;

        Ok(updated_at)
    }

    // Waits until the IAM config is loaded; the context ending first is the error.
    pub async fn await_config_loaded(&self, ctx: &Ctx) -> Result<()> {
        tokio::select! {
            _ = self.config_loaded.cancelled() => Ok(()),
            _ = ctx.cancelled() => Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))),
        }
    }

    // ListBucketUsers - list all users who can access this 'bucket'
    pub async fn list_bucket_users(&self, ctx: &Ctx, bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        self.store().get_bucket_users(bucket)
    }

    // ListUsers - list all users.
    pub async fn list_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        Ok(self.store().get_users())
    }

    // ListLDAPUsers - list LDAP users which has
    pub async fn list_ldap_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.initialized_store()?;

        if *self.users_sys_type.read() != LDAP_USERS_SYS_TYPE {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        self.await_config_loaded(ctx).await?;
        let sts_map = self.store().get_all_sts_user_mappings(Some(&|dn: &str| self.ldap_config.read().is_ldap_user_dn(dn))).await?;
        Ok(sts_map
            .iter()
            .map(|(user, policy)| (user.clone(), admin_types::UserInfo { policy_name: policy.clone(), status: STATUS_ENABLED.to_string().into(), ..Default::default() }))
            .collect())
    }
}
