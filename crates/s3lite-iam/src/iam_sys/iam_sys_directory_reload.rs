use crate::*;
use crate::prelude::*;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::tls as xtls;
use crate::internal::config::identity::openid;
use s3lite_types::reloc::iam::IAMUserType;
use s3lite_ctx::Ctx;
use crate::admin_types;
use std::collections::HashMap;

#[async_trait::async_trait]
impl LdapDirectory for IAMSys {
    async fn list_ldap_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        IAMSys::list_ldap_users(self, ctx).await
    }
    async fn query_ldap_policy_entities(&self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        IAMSys::query_ldap_policy_entities(self, ctx, query).await
    }
    async fn normalize_ldap_access_keypairs(&self, ctx: &Ctx, access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>) -> (Vec<String>, Option<anyhow::Error>) {
        IAMSys::normalize_ldap_access_keypairs(self, ctx, access_key_map).await
    }
    async fn normalize_ldap_mapping_import(&self, ctx: &Ctx, is_group: bool, policy_map: &mut HashMap<String, MappedPolicy>) -> Result<Vec<String>> {
        IAMSys::normalize_ldap_mapping_import(self, ctx, is_group, policy_map).await
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for IAMSys {
    async fn get_service_account_identity(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        IAMSys::get_service_account_identity(self, ctx, access_key).await
    }
    async fn get_temp_account(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        IAMSys::get_temp_account(self, ctx, access_key).await
    }
    async fn list_policy_docs(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        IAMSys::list_policy_docs(self, ctx, bucket_name).await
    }
}

#[async_trait::async_trait]
impl IamPeerReload for IAMSys {
    async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Result<()> {
        IAMSys::load_policy(self, ctx, policy_name).await
    }
    async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Result<()> {
        IAMSys::load_policy_mapping(self, ctx, user_or_group, user_type, is_group).await
    }
    async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, user_type: IAMUserType) -> Result<()> {
        IAMSys::load_user_by_access_key(self, ctx, access_key, user_type).await
    }
    async fn load_user_after_delete(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        IAMSys::load_user_after_delete(self, ctx, access_key).await
    }
    async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        IAMSys::load_service_account(self, ctx, access_key).await
    }
}

#[async_trait::async_trait]
impl IamGroupReload for IAMSys {
    async fn load_group(&self, ctx: &Ctx, group: &str) -> Result<()> {
        IAMSys::load_group(self, ctx, group).await
    }
}

impl IdentityProviderSettings for IAMSys {
    fn ldap_config(&self) -> &parking_lot::RwLock<xldap::Config> {
        &self.ldap_config
    }
    fn open_id_config(&self) -> &parking_lot::RwLock<openid::Config> {
        &self.open_id_config
    }
    fn sts_tls_config(&self) -> &parking_lot::RwLock<xtls::Config> {
        &self.ststls_config
    }
}
