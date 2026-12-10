use super::*;

#[async_trait::async_trait]
impl CredentialLookup for IamMetricsHandle {
    async fn check_key(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, bool)> {
        panic!("a metrics read must not call check_key");
    }

    async fn get_user(&self, _ctx: &Ctx, _access_key: &str) -> (UserIdentity, bool) {
        panic!("a metrics read must not call get_user");
    }

    fn identity_record(&self, _access_key: &str) -> Result<(UserIdentity, bool)> {
        panic!("a metrics read must not call identity_record");
    }

    fn is_temp_user(&self, _name: &str) -> Result<(bool, String)> {
        panic!("a metrics read must not call is_temp_user");
    }

    fn is_service_account(&self, _name: &str) -> Result<(bool, String)> {
        panic!("a metrics read must not call is_service_account");
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for IamMetricsHandle {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        panic!("a metrics read must not call notify_for_user");
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        panic!("a metrics read must not call notify_for_service_account");
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        panic!("a metrics read must not call notify_for_group");
    }
}

#[async_trait::async_trait]
impl PolicyAdministration for IamMetricsHandle {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        panic!("a metrics read must not call set_policy");
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        panic!("a metrics read must not call delete_policy");
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        panic!("a metrics read must not call info_policy");
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        panic!("a metrics read must not call list_policies");
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        panic!("a metrics read must not call current_policies");
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for IamMetricsHandle {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        panic!("a metrics read must not call policy_db_set");
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        panic!("a metrics read must not call policy_db_get");
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("a metrics read must not call policy_db_update_builtin");
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("a metrics read must not call policy_db_update_ldap");
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        panic!("a metrics read must not call get_combined_policy");
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for IamMetricsHandle {
    async fn query_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("a metrics read must not call query_policy_entities");
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("a metrics read must not call list_bucket_users");
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        panic!("a metrics read must not call get_role_policy");
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        panic!("a metrics read must not call iam_policy_claim_name_open_id");
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        panic!("a metrics read must not call get_users_sys_type");
    }
}

#[async_trait::async_trait]
impl LdapDirectory for IamMetricsHandle {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("a metrics read must not call list_ldap_users");
    }

    async fn query_ldap_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("a metrics read must not call query_ldap_policy_entities");
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        panic!("a metrics read must not call normalize_ldap_access_keypairs");
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        panic!("a metrics read must not call normalize_ldap_mapping_import");
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for IamMetricsHandle {
    async fn get_service_account_identity(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("a metrics read must not call get_service_account_identity");
    }

    async fn get_temp_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("a metrics read must not call get_temp_account");
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        panic!("a metrics read must not call list_policy_docs");
    }
}

#[async_trait::async_trait]
impl IamPeerReload for IamMetricsHandle {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        panic!("a metrics read must not call load_policy");
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Result<()> {
        panic!("a metrics read must not call load_policy_mapping");
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        panic!("a metrics read must not call load_user_by_access_key");
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("a metrics read must not call load_user_after_delete");
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("a metrics read must not call load_service_account");
    }
}

#[async_trait::async_trait]
impl IamGroupReload for IamMetricsHandle {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        panic!("a metrics read must not call load_group");
    }
}

impl IdentityProviderSettings for IamMetricsHandle {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        panic!("a metrics read must not call ldap_config");
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        panic!("a metrics read must not call open_id_config");
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        panic!("a metrics read must not call sts_tls_config");
    }
}
