use s3lite_iam_store::IAMStoreSys;
use s3lite_iam_store::{CleanEntitiesQuery, admin_types};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{REG_USER, STS_USER, get_policy_doc_path, new_policy_doc};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::pkg::policy::Policy;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;

#[tokio::test]
async fn a_policy_notification_keeps_the_previous_document_until_the_new_revision_can_be_read() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let name = "audit";
    let path = get_policy_doc_path(name);
    let first_update = store.set_policy(&ctx, name, audit_policy()).await.unwrap();
    let replacement = Policy::unmarshal_json(br#"{
        "Version": "2012-10-17",
        "Statement": [{"Effect": "Allow", "Action": "s3:ListBucket", "Resource": "arn:aws:s3:::reports"}]
    }"#).unwrap();
    let mut revised = new_policy_doc(replacement.clone());
    revised.create_date = first_update.clone();
    revised.update_date = first_update.clone() + std::time::Duration::from_secs(1);
    store.save_iam_config(&ctx, &revised, &path, Vec::new()).await.unwrap();

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = store.policy_notification_handler(&ctx, name).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    let cached = store.get_policy_doc(name).unwrap();
    assert_eq!(cached.policy, audit_policy());
    assert_eq!(cached.update_date, first_update);

    store.policy_notification_handler(&ctx, name).await.unwrap();
    let cached = store.get_policy_doc(name).unwrap();
    assert_eq!(cached.policy, replacement);
    assert_eq!(cached.update_date, revised.update_date);
}

#[tokio::test]
async fn policy_admin_operations_reject_empty_names_and_empty_documents() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let key = MappedPolicyKey { name: "", user_type: REG_USER, is_group: false };
    let error = store.policy_db_set(&ctx, key, "audit").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.policy_notification_handler(&ctx, "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.delete_policy(&ctx, "", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.set_policy(&ctx, "", audit_policy()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.set_policy(&ctx, "audit", Policy::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert!(s3lite_errkit::has(&store.get_policy_doc("audit").err().unwrap(), &IamError::NoSuchPolicy));
}

#[tokio::test]
async fn a_failed_policy_deletion_leaves_the_cached_document_and_can_be_retried() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let name = "audit";
    let path = get_policy_doc_path(name);
    store.set_policy(&ctx, name, audit_policy()).await.unwrap();

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = store.delete_policy(&ctx, name, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert_eq!(store.get_policy_doc(name).unwrap().policy, audit_policy());
    assert!(!store.revision_index().get(&path).deleted);

    store.delete_policy(&ctx, name, false).await.unwrap();
    assert!(s3lite_errkit::has(&store.get_policy_doc(name).err().unwrap(), &IamError::NoSuchPolicy));
    assert!(store.revision_index().get(&path).deleted);
}


/// A store with a local user, two directory users and two groups, each with an assigned policy.
async fn store_with_assignments(ctx: &Ctx, parent: &str, outside: &str) -> IAMStoreSys {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(ctx, "local-reader", request).await.unwrap();
    store.add_users_to_group(ctx, "auditors", Vec::new()).await.unwrap();
    store.add_users_to_group(ctx, "other-auditors", Vec::new()).await.unwrap();
    store.set_policy(ctx, "view-reports", audit_policy()).await.unwrap();
    store.set_policy(ctx, "audit", audit_policy()).await.unwrap();
    for (name, user_type, is_group, policy) in [
        ("local-reader", REG_USER, false, "view-reports"),
        (parent, STS_USER, false, "audit"),
        (outside, STS_USER, false, "audit"),
        ("auditors", REG_USER, true, "audit"),
        ("other-auditors", REG_USER, true, "audit"),
    ] {
        let key = MappedPolicyKey { name, user_type, is_group };
        store.policy_db_set(ctx, key, policy).await.unwrap();
    }
    store
}

#[tokio::test]
async fn an_all_policies_query_combines_sorted_local_and_directory_assignments() {
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    let store = store_with_assignments(&ctx, parent, "uid=reader,dc=other").await;
    let users = |name: &str| !name.ends_with("dc=other");
    let groups = |name: &str| name == "auditors";

    let listed = store.list_policy_mappings(CleanEntitiesQuery::default(), Some(&users), Some(&groups), None).await;
    assert!(listed.user_mappings.is_empty() && listed.group_mappings.is_empty());
    let [audit, reports] = listed.policy_mappings.as_slice() else {
        panic!("expected the two assigned policies");
    };
    assert_eq!((audit.policy.as_str(), reports.policy.as_str()), ("audit", "view-reports"));
    assert_eq!(audit.users, [parent]);
    assert_eq!(audit.groups, ["auditors"]);
    assert_eq!(reports.users, ["local-reader"]);

    let only_group = CleanEntitiesQuery {
        groups: s3lite_iam_store::s3_client::pkg::set::create_string_set(["auditors"]),
        ..Default::default()
    };
    let listed = store.list_policy_mappings(only_group, None, None, None).await;
    assert_eq!(listed.group_mappings.len(), 1);
    assert_eq!(listed.group_mappings[0].group, "auditors");
    assert!(listed.policy_mappings.is_empty());
}
