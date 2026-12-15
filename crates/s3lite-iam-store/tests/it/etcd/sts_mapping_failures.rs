use s3lite_iam_store::{CleanEntitiesQuery, admin_types};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{REG_USER, STS_USER, get_mapped_policy_path};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;

// The STS mappings of the key-value backend are read as one batch. A record
// that cannot be decoded costs the listing its STS entries, but the listing
// still answers for what the cache holds.
#[tokio::test]
async fn a_damaged_sts_mapping_record_leaves_the_rest_of_the_listing_intact() {
    let (backend, _) = local_etcd();
    let ctx = Ctx::background();
    backend.client.put(&get_mapped_policy_path("session-token", STS_USER, false), b"{", None).await.unwrap();
    let store = initialized_store(backend);

    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "reader", request).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false }, "reports").await.unwrap();

    let listed = store.list_policy_mappings(CleanEntitiesQuery::default(), None, None, None).await;
    let reports = listed.policy_mappings.iter().find(|entities| entities.policy == "reports").expect("the policy is listed once");
    assert_eq!(reports.users, ["reader"], "the damaged STS record is not listed and takes no other mapping with it");
    assert!(reports.groups.is_empty());
}
