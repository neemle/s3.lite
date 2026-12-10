use super::*;

#[async_trait::async_trait]
impl PolicyAdministration for TestDirectory {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(set_policy))
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(delete_policy))
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        panic!("unexpected IAM call to {}", stringify!(info_policy))
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        panic!("unexpected IAM call to {}", stringify!(list_policies))
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        panic!("unexpected IAM call to {}", stringify!(current_policies))
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for TestDirectory {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_set))
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_get))
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_update_builtin))
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_update_ldap))
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        panic!("unexpected IAM call to {}", stringify!(get_combined_policy))
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for TestDirectory {
    async fn query_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("unexpected IAM call to {}", stringify!(query_policy_entities))
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("unexpected IAM call to {}", stringify!(list_bucket_users))
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        panic!("unexpected IAM call to {}", stringify!(get_role_policy))
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        panic!("unexpected IAM call to {}", stringify!(iam_policy_claim_name_open_id))
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        self.users_sys_type.clone()
    }
}

#[async_trait::async_trait]
impl LdapDirectory for TestDirectory {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("unexpected IAM call to {}", stringify!(list_ldap_users))
    }

    async fn query_ldap_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("unexpected IAM call to {}", stringify!(query_ldap_policy_entities))
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        panic!("unexpected IAM call to {}", stringify!(normalize_ldap_access_keypairs))
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        panic!("unexpected IAM call to {}", stringify!(normalize_ldap_mapping_import))
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for TestDirectory {
    async fn get_service_account_identity(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_service_account_identity))
    }

    async fn get_temp_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_temp_account))
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        panic!("unexpected IAM call to {}", stringify!(list_policy_docs))
    }
}

#[async_trait::async_trait]
impl IamPeerReload for TestDirectory {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_policy))
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_policy_mapping))
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_user_by_access_key))
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_user_after_delete))
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_service_account))
    }
}

#[async_trait::async_trait]
impl IamGroupReload for TestDirectory {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_group))
    }
}

impl IdentityProviderSettings for TestDirectory {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        &self.ldap
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        &self.open_id
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        &self.tls
    }
}

impl IamRevocationRecords for TestDirectory {
    fn revocation_record_count(&self) -> Option<usize> {
        panic!("unexpected IAM call to {}", stringify!(revocation_record_count))
    }
}

impl IamRefreshStatistics for TestDirectory {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(last_refresh_time_unix_nano))
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        panic!(
            "unexpected IAM call to {}",
            stringify!(last_refresh_duration_milliseconds)
        )
    }

    fn total_refresh_successes(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(total_refresh_successes))
    }

    fn total_refresh_failures(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(total_refresh_failures))
    }
}
