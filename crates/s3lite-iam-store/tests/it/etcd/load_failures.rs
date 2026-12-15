use s3lite_types::reloc::iam::{
    IAM_CONFIG_GROUPS_PREFIX, IAM_CONFIG_POLICIES_PREFIX, IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX,
    IAM_CONFIG_POLICY_DB_GROUPS_PREFIX, IAM_CONFIG_POLICY_DB_USERS_PREFIX, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX,
    IAM_CONFIG_STS_PREFIX, IAM_CONFIG_USERS_PREFIX,
};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;

// The etcd cache load reads one kind of record after another; a read that fails
// part-way must abort the load and leave the records already in memory alone.

#[tokio::test]
async fn an_etcd_read_failure_aborts_the_cache_load_and_keeps_the_cached_records() {
    for (label, prefix) in [
        ("policy documents", IAM_CONFIG_POLICIES_PREFIX),
        ("regular users", IAM_CONFIG_USERS_PREFIX),
        ("groups", IAM_CONFIG_GROUPS_PREFIX),
        ("user policy mappings", IAM_CONFIG_POLICY_DB_USERS_PREFIX),
        ("sts policy mappings", IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX),
        ("group policy mappings", IAM_CONFIG_POLICY_DB_GROUPS_PREFIX),
        ("service accounts", IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX),
        ("temporary credentials", IAM_CONFIG_STS_PREFIX),
    ] {
        let (storage, backend) = local_etcd();
        let store = initialized_store(storage);
        let ctx = Ctx::background();
        store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();

        *backend.read_failure.lock().unwrap() = Some((format!("tenant/{prefix}").into_bytes(), std::io::ErrorKind::ConnectionReset));
        let error = store.load_iam_cache(&ctx, false).await.unwrap_err();

        assert!(error.downcast_ref::<std::io::Error>().is_some_and(|failure| failure.kind() == std::io::ErrorKind::ConnectionReset), "{label}: {error:#}");
        assert_eq!(store.get_policy_doc("reports").unwrap().policy, reports_policy(), "{label}");
    }
}
