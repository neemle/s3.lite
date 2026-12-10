use super::*;

#[async_trait::async_trait]
impl PolicyAssignment for TestIam {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        self.unused()
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        self.unused()
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.unused()
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.unused()
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for TestIam {
    async fn query_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        self.unused()
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.unused()
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        self.unused()
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        self.unused()
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        self.unused()
    }
}

#[async_trait::async_trait]
impl LdapDirectory for TestIam {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.unused()
    }

    async fn query_ldap_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        self.unused()
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        self.unused()
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamPeerReload for TestIam {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        self.unused()
    }

    async fn load_policy_mapping(&self, _ctx: &Ctx, _user_or_group: &str, _user_type: IAMUserType, _is_group: bool) -> Result<()> {
        self.unused()
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        self.unused()
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        self.unused()
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamGroupReload for TestIam {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for TestIam {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        self.unused()
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        self.unused()
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        self.unused()
    }
}

impl IdentityProviderSettings for TestIam {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        self.unused()
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        self.unused()
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        self.unused()
    }
}

impl IamRevocationRecords for TestIam {
    fn revocation_record_count(&self) -> Option<usize> {
        self.unused()
    }
}

impl IamRefreshStatistics for TestIam {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        self.unused()
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        self.unused()
    }

    fn total_refresh_successes(&self) -> u64 {
        self.unused()
    }

    fn total_refresh_failures(&self) -> u64 {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for TestIam {
    async fn get_service_account_identity(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        self.unused()
    }

    async fn get_temp_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        self.unused()
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamRevisionProtocol for TestIam {
    async fn peer_iam_revisions(&self, _app: &'static AppState, _ctx: &Ctx, _batch_json: &[u8]) -> Result<IamRevisionsReply> {
        self.unused()
    }
}

// The batch policy port: the two policies a job principal is decided with, and whether the store could answer at all.
#[derive(Default)]
pub(crate) struct TestBatchPolicies {
    pub(crate) mapped: Option<policy::Policy>,
    pub(crate) session: Option<policy::Policy>,
    pub(crate) failure: Option<String>,
    pub(crate) asked: RwLock<Vec<(String, bool, bool)>>,
    pub(crate) asked_versions: RwLock<Vec<(String, Option<Vec<String>>)>>,
}

// The snapshot of the store the authorization holds across one decision.
pub(crate) struct TestSnapshot;

impl BatchPolicySnapshotHandle for TestSnapshot {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[async_trait::async_trait]
impl IamBatchPolicies for TestBatchPolicies {
    async fn batch_snapshot(&self, _ctx: &Ctx) -> Box<dyn BatchPolicySnapshotHandle> {
        Box::new(TestSnapshot)
    }

    async fn batch_local_policies(
        &self,
        _principal: &BatchJobPrincipal,
        args: &policy::Args,
        with_mapped: bool,
        snapshot: Option<&dyn BatchPolicySnapshotHandle>,
    ) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        self.asked.write().push((args.action.to_string(), with_mapped, snapshot.is_some()));
        self.asked_versions.write().push((args.action.to_string(), args.condition_values.get("versionid").cloned()));
        if let Some(text) = &self.failure {
            return Err(anyhow!("{text}"));
        }
        Ok((self.mapped.clone(), self.session.clone()))
    }
}

// A process state whose IAM has loaded and answers for the submitter, with the batch policy port installed. The state
// outlives the test: the slots it installs are read through `AuthCtx<'static>`.
pub(crate) fn state_with_batch_authz(iam: TestIam, policies: TestBatchPolicies) -> &'static AppState {
    state_with_policies(iam, Arc::new(policies))
}

// The same, with the policy port kept shared so a test can read what the authorization asked it.
pub(crate) fn state_with_policies(iam: TestIam, policies: Arc<TestBatchPolicies>) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.iam.iam_sys.svc_set(Some(Arc::new(iam)));
    app.iam.install_batch_policies(policies);
    app
}
