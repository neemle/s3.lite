use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    GLOBAL_CONTEXT, IAMUserType, IamError, IamGroupSnapshot, LDAP_USERS_SYS_TYPE,
    MappedPolicyKey, NewServiceAccountOpts, RequestError, STS_USER, UpdateServiceAccountOpts,
    admin_types, err_sr_invalid_request, iam_log_if, svc_acct_claims_have_embedded_policy,
    time_is_zero, with_iam_replication_time, wrap_sr_err,
};
use anyhow::anyhow;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{iam_replication_result, parse_session_policy};

impl SiteReplicationSys {
/// Whether the local service account is newer than the change a peer sent, so that the change is stale.
    pub(super) async fn service_account_is_newer(&self, ctx: &s3lite_ctx::Ctx, access_key: &str, updated_at: Timestamp) -> bool {
        !time_is_zero(&updated_at) && self.deps().iam_sys().get_service_account_identity(ctx, access_key).await.is_ok_and(|(account, _)| account.updated_at > updated_at)
    }

/// PeerIAMUserChangeHandler - copies IAM user to local.
    pub async fn peer_iam_user_change_handler(&self, change: Option<admin_types::SRIAMUser>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let Some(change) = change else {
            return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
        };
        let iam_sys = &self.deps().iam_sys();
        // skip overwrite of local update if peer sent stale info
        if !change.is_delete_req && !time_is_zero(&updated_at) && iam_sys.get_user_info(&ctx, &change.access_key).await.is_ok_and(|user_info| user_info.updated_at > updated_at) {
            return Ok(());
        }

        let result = if change.is_delete_req {
            iam_sys.delete_user(&ctx, &change.access_key, true).await
        } else {
            let Some(user_req) = change.user_req.clone() else {
                return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
            };
            self.save_peer_user(&ctx, &change.access_key, user_req).await
        };
        result.or_else(iam_replication_result)
    }

pub(super) async fn save_peer_user(&self, ctx: &s3lite_ctx::Ctx, access_key: &str, user_req: admin_types::AddOrUpdateUserReq) -> Result<()> {
        let iam_sys = &self.deps().iam_sys();
        if !user_req.status.is_empty() && user_req.secret_key.is_empty() {
            // Status is set without secretKey updates means we are
            // only changing the account status.
            return iam_sys.set_user_status(ctx, access_key, user_req.status.clone()).await.map(|_| ());
        }
        // We don't allow internal user creation with LDAP enabled for now
        // (both sites must have LDAP disabled).
        if iam_sys.ldap_config().read().enabled() {
            return Err(sentinel!(IamError::IAMActionNotAllowed));
        }
        iam_sys.create_user(ctx, access_key, user_req).await.map(|_| ())
    }

/// PeerGroupInfoChangeHandler - copies group changes to local.
    pub async fn peer_group_info_change_handler(&self, change: Option<admin_types::SRGroupInfo>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let Some(change) = change else {
            return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
        };
        let update_request = change.update_req.clone();

        // skip overwrite of local update if peer sent stale info
        if !time_is_zero(&updated_at)
            && (!update_request.is_remove || !update_request.members.is_empty())
            && self.deps().iam_sys().get_group_description(&update_request.group).await.is_ok_and(|description| description.updated_at > updated_at)
        {
            return Ok(());
        }

        match self.apply_group_change(&ctx, &update_request).await {
            Err(error) if !s3lite_errkit::has(&error, &IamError::NoSuchGroup) => iam_replication_result(error),
            _ => Ok(()),
        }
    }

pub(super) async fn apply_group_change(&self, ctx: &s3lite_ctx::Ctx, update_request: &admin_types::GroupAddRemove) -> Result<()> {
        let iam_sys = &self.deps().iam_sys();
        if update_request.is_remove {
            return iam_sys.remove_users_from_group(ctx, &update_request.group, update_request.members.clone()).await.1;
        }
        let enabled = update_request.status == admin_types::GROUP_ENABLED;
        let has_snapshot = ctx.value::<IamGroupSnapshot>().is_some();
        if !has_snapshot && !update_request.status.is_empty() && update_request.members.is_empty() {
            return iam_sys.set_group_status(ctx, &update_request.group, enabled).await.map(|_| ());
        }
        if iam_sys.ldap_config().read().enabled() {
            // We don't allow internal group manipulation in this API when
            // LDAP is enabled for now (both sites must have LDAP disabled).
            return Err(sentinel!(IamError::IAMActionNotAllowed));
        }
        iam_sys.add_users_to_group(ctx, &update_request.group, update_request.members.clone()).await.map(|_| ())?;
        if update_request.status.is_empty() {
            return Ok(());
        }
        iam_sys.set_group_status(ctx, &update_request.group, enabled).await.map(|_| ())
    }

/// PeerSvcAccChangeHandler - copies service-account change to local.
    pub async fn peer_svc_acc_change_handler(&self, change: Option<admin_types::SRSvcAccChange>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let Some(change) = change else {
            return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
        };
        let result = if let Some(create) = &change.create {
            self.create_service_account_from_peer(&ctx, create, updated_at).await
        } else if let Some(update) = &change.update {
            self.update_service_account_from_peer(&ctx, update, updated_at).await
        } else if let Some(delete) = &change.delete {
            self.delete_service_account_from_peer(&ctx, &delete.access_key, updated_at).await
        } else {
            Ok(())
        };
        result.or_else(iam_replication_result)
    }

pub(super) async fn create_service_account_from_peer(&self, ctx: &s3lite_ctx::Ctx, create: &admin_types::SRSvcAccCreate, updated_at: Timestamp) -> Result<()> {
        let session_policy = parse_session_policy(&create.session_policy)?;
        // skip overwrite of local update if peer sent stale info
        if !create.access_key.is_empty() && self.service_account_is_newer(ctx, &create.access_key, updated_at).await {
            return Ok(());
        }
        let claims: serde_json::Map<String, serde_json::Value> = create.claims.clone().into_iter().collect();
        let options = NewServiceAccountOpts {
            access_key: create.access_key.clone(),
            secret_key: create.secret_key.clone(),
            status: create.status.clone(),
            session_policy,
            preserve_empty_embedded_policy: svc_acct_claims_have_embedded_policy(&claims),
            claims,
            name: create.name.clone(),
            description: create.description.clone(),
            expiration: create.expiration,
            ..Default::default()
        };
        self.deps().iam_sys().new_service_account(ctx, &create.parent, create.groups.clone(), options).await.map(|_| ())
    }

pub(super) async fn update_service_account_from_peer(&self, ctx: &s3lite_ctx::Ctx, update: &admin_types::SRSvcAccUpdate, updated_at: Timestamp) -> Result<()> {
        let session_policy = parse_session_policy(&update.session_policy)?;
        // skip overwrite of local update if peer sent stale info
        if self.service_account_is_newer(ctx, &update.access_key, updated_at).await {
            return Ok(());
        }
        let options = UpdateServiceAccountOpts {
            secret_key: update.secret_key.clone(),
            status: update.status.clone(),
            name: update.name.clone(),
            description: update.description.clone(),
            session_policy,
            expiration: update.expiration,
            ..Default::default()
        };
        self.deps().iam_sys().update_service_account(ctx, &update.access_key, options).await.map(|_| ())
    }

pub(super) async fn delete_service_account_from_peer(&self, ctx: &s3lite_ctx::Ctx, access_key: &str, updated_at: Timestamp) -> Result<()> {
        // skip overwrite of local update if peer sent stale info
        if self.service_account_is_newer(ctx, access_key, updated_at).await {
            return Ok(());
        }
        self.deps().iam_sys().delete_service_account(ctx, access_key, true).await
    }

/// PeerPolicyMappingHandler - copies policy mapping to local.
    pub async fn peer_policy_mapping_handler(&self, mapping: Option<admin_types::SRPolicyMapping>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let Some(mapping) = mapping else {
            return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
        };
        // When LDAP is enabled, we verify that the user or group exists in LDAP and
        // use the normalized form of the entityName (which will be an LDAP DN).
        let user_type = mapping.user_type as IAMUserType;
        let mut entity_name = mapping.user_or_group.clone();

        if !mapping.policy.is_empty() && self.deps().iam_sys().get_users_sys_type() == LDAP_USERS_SYS_TYPE && user_type == STS_USER {
            entity_name = self.ldap_entity_name(&ctx, &entity_name, mapping.is_group)?;
        }

        let result = self.deps().iam_sys().policy_db_set(&ctx, MappedPolicyKey { name: &entity_name, user_type, is_group: mapping.is_group }, &mapping.policy).await.map(|_| ());
        result.or_else(iam_replication_result)
    }

/// Validates that the user or group exists in LDAP and returns the normalized form of its name (an LDAP DN).
    pub(super) fn ldap_entity_name(&self, ctx: &s3lite_ctx::Ctx, entity_name: &str, is_group: bool) -> Result<String> {
        let ldap_config = self.deps().iam_sys().ldap_config().read();
        if is_group {
            return match ldap_config.get_validated_group_dn(None, entity_name) {
                Err(error) => {
                    iam_log_if(ctx, error, &[]);
                    // TODO(port): Go dereferences the nil result here (foundGroupDN.NormDN) after logging
                    Ok(entity_name.to_string())
                }
                Ok((Some(found_group_dn), true)) => Ok(found_group_dn.norm_dn),
                Ok(_) => Err(wrap_sr_err(sentinel!(IamError::NoSuchGroup)).into()),
            };
        }
        match ldap_config.get_validated_dn_for_username(entity_name) {
            Err(error) => {
                iam_log_if(ctx, error, &[]);
                // TODO(port): Go dereferences the nil result here (foundUserDN.NormDN) after logging
                Ok(entity_name.to_string())
            }
            Ok(None) => Err(wrap_sr_err(sentinel!(IamError::NoSuchUser)).into()),
            Ok(Some(found_user_dn)) => Ok(found_user_dn.norm_dn),
        }
    }

/// PeerSTSAccHandler - replicates STS credential locally.
    pub async fn peer_sts_acc_handler(&self, sts_cred: Option<admin_types::SRSTSCredential>, updated_at: Timestamp) -> Result<()> {
        let ctx = with_iam_replication_time(&GLOBAL_CONTEXT, updated_at);
        let Some(sts_cred) = sts_cred else {
            return Err(err_sr_invalid_request(sentinel!(RequestError::InvalidArgument)));
        };
        let iam_sys = &self.deps().iam_sys();
        // skip overwrite of local update if peer sent stale info
        if !time_is_zero(&updated_at) && iam_sys.get_temp_account(&ctx, &sts_cred.access_key).await.is_ok_and(|(account, _)| account.updated_at > updated_at) {
            return Ok(());
        }
        let (mut cred, ldap_user_name) = self.verified_sts_credentials(&sts_cred)?;
        if let Some(ldap_user_name) = ldap_user_name {
            // Need to lookup the groups from LDAP.
            let (_, ldap_groups) = iam_sys
                .ldap_config()
                .read()
                .lookup_user_dn(&ldap_user_name)
                .map_err(|error| anyhow!("unable to query LDAP server for {ldap_user_name}: {error}"))?;
            cred.groups = ldap_groups;
        }

        // Set these credentials to IAM.
        let access_key = cred.access_key.clone();
        iam_sys
            .set_temp_user(&ctx, &access_key, cred, &sts_cred.parent_policy_mapping)
            .await
            .map(|_| ())
            .or_else(|error| iam_replication_result(anyhow!("unable to save STS credential and/or parent policy mapping: {error}")))
    }
}
