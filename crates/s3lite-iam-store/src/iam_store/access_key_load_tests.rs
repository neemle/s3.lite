use super::*;
use crate::iam_object_store::object_backend_tests::{audit_policy, local_objects, object_store_sys};

#[tokio::test]
async fn lazy_loading_with_group_refresh_recovers_membership_and_its_policy() {
    let (backend, records) = local_objects();
    let writer = object_store_sys(backend);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-store-reader-key".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default()
    };
    writer.add_user(&ctx, "reader", request).await.unwrap();
    writer.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    writer.policy_db_set(&ctx, key, "audit").await.unwrap();
    let reopened = new_iam_object_store(Some(records), SRV_USERS_SYS_TYPE.get().to_owned(), writer.auth);
    let observer = object_store_sys(reopened);
    let loader = AccessKeyLoad { store: &observer, access_key: "reader", group_load: true };
    loader.load(&ctx).await.unwrap();

    assert_eq!(observer.get_user_info("reader").await.unwrap().member_of, ["readers"]);
    assert_eq!(observer.get_group_description("readers").await.unwrap().policy, "audit");
    assert_eq!(observer.policy_db_get("reader", &[]).await.unwrap(), ["audit"]);
}
