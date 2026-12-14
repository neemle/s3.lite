use s3lite_iam_store::IAMEtcdStore;
use s3lite_iam_store::{IAMStoreSys, admin_types, save_iam_format};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{MappedPolicyMap, STATUS_DISABLED, STATUS_ENABLED, STS_USER};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_iam_store::pkg::policy::Policy;

pub(super) fn initialized_store(backend: IAMEtcdStore) -> IAMStoreSys {
    IAMStoreSys {
        auth: backend.auth,
        iam_storage_api: Arc::new(backend),
        write_mu: Default::default(),
        group: None,
        policy: None,
    }
}

#[tokio::test]
async fn group_membership_updates_are_persisted_and_group_deletion_requires_an_empty_group() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    assert_eq!(store.get_user_info("reader").await.unwrap().member_of, ["readers"]);
    let group = store.get_group_description("readers").await.unwrap();
    assert_eq!(group.members, ["reader"]);
    assert_eq!(group.status, STATUS_ENABLED);

    let error = store.remove_users_from_group(&ctx, "readers", Vec::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::GroupNotEmpty));
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"]);

    store.set_group_status(&ctx, "readers", false).await.unwrap();
    let mut groups = HashMap::new();
    store.load_group(&ctx, "readers", &mut groups).await.unwrap();
    assert_eq!(groups["readers"].status, STATUS_DISABLED);
    store.remove_users_from_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    assert!(store.get_user_info("reader").await.unwrap().member_of.is_empty());
    store.remove_users_from_group(&ctx, "readers", Vec::new()).await.unwrap();
    store.load_iam_cache(&ctx, false).await.unwrap();
    let error = store.get_group_description("readers").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));
}

#[tokio::test]
async fn external_identity_mappings_reload_and_removed_mappings_stay_removed() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    save_iam_format(&store.auth, &ctx, store.iam_storage_api.as_ref()).await.unwrap();
    let definition = Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::audit"
    }]}"#).unwrap();
    store.set_policy(&ctx, "audit", definition.clone()).await.unwrap();
    let key = MappedPolicyKey { name: "directory-reader", user_type: STS_USER, is_group: false };
    let error = store.policy_db_set(&ctx, key, "absent-policy").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));

    store.policy_db_set(&ctx, key, "audit").await.unwrap();
    store.load_iam_cache(&ctx, true).await.unwrap();
    assert_eq!(store.rlock().iam_sts_policy_map.get(key.name).unwrap().policies, "audit");
    assert_eq!(store.list_policies(&ctx, "audit").await.unwrap()["audit"], definition);

    store.policy_db_set(&ctx, key, "").await.unwrap();
    store.load_iam_cache(&ctx, false).await.unwrap();
    assert!(!store.rlock().iam_sts_policy_map.contains_key(key.name));
    let records = MappedPolicyMap::new();
    let error = store.load_mapped_policy(&ctx, key, &records).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
    assert!(records.is_empty());
}
