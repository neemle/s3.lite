//! Canned policies, their assignment to users and groups, and the queries over the mappings.
#![warn(unused_must_use)]
use crate::ports::iam::MappedPolicyKey;
use anyhow::Result;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{MappedPolicy, UsersSysType};
use std::collections::HashMap;

#[async_trait::async_trait]
pub trait PolicyAdministration: Send + Sync {
    async fn set_policy(&self, ctx: &Ctx, policy_name: &str, new_policy: policy::Policy) -> Result<Timestamp>;
    async fn delete_policy(&self, ctx: &Ctx, policy_name: &str, notify_peers: bool) -> Result<()>;
    fn info_policy(&self, policy_name: &str) -> Result<admin_types::PolicyInfo>;
    async fn list_policies(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, policy::Policy>>;
    async fn current_policies(&self, policy_name: &str) -> Result<String>;
}

#[async_trait::async_trait]
pub trait PolicyAssignment: Send + Sync {
    async fn policy_db_set(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, policy: &str) -> Result<Timestamp>;
    async fn policy_db_get(&self, name: &str, groups: &[String]) -> Result<Vec<String>>;
    async fn policy_db_update_builtin(&self, ctx: &Ctx, is_attach: bool, request: admin_types::PolicyAssociationReq) -> Result<(Timestamp, Vec<String>, Vec<String>)>;
    async fn policy_db_update_ldap(&self, ctx: &Ctx, is_attach: bool, request: admin_types::PolicyAssociationReq) -> Result<(Timestamp, Vec<String>, Vec<String>)>;
    async fn get_combined_policy(&self, policies: &[String]) -> Result<policy::Policy>;
}

#[async_trait::async_trait]
pub trait PolicyEntityQueries: Send + Sync {
    async fn query_policy_entities(&self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult>;
    async fn list_bucket_users(&self, ctx: &Ctx, bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>>;
    fn get_role_policy(&self, arn_str: &str) -> Result<(arn::ARN, String)>;
    fn iam_policy_claim_name_open_id(&self) -> String;
    fn get_users_sys_type(&self) -> UsersSysType;
}

/// The LDAP flavour of the directory (only meaningful when the users system is LDAP).
#[async_trait::async_trait]
pub trait LdapDirectory: Send + Sync {
    async fn list_ldap_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>>;
    async fn query_ldap_policy_entities(&self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult>;
    async fn normalize_ldap_access_keypairs(&self, ctx: &Ctx, access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>) -> (Vec<String>, Option<anyhow::Error>);
    async fn normalize_ldap_mapping_import(&self, ctx: &Ctx, is_group: bool, policy_map: &mut HashMap<String, MappedPolicy>) -> Result<Vec<String>>;
}
