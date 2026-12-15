use s3lite_iam_store::new_iam_etcd_store;
use s3lite_iam_store::with_iam_replication_time;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, MappedPolicyMap, REG_USER, STS_USER, get_mapped_policy_path, get_policy_doc_path,
    new_mapped_policy, new_policy_doc,
};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use super::credential_workflows::{add_reader, service_credentials};
use super::store_workflows::initialized_store;
use s3lite_iam_store::pkg::policy::{DEFAULT_POLICIES, Policy};
use s3lite_time::Timestamp;

pub(super) fn reports_policy() -> Policy {
    Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::reports"
    }]}"#).unwrap()
}

fn audit_policy() -> Policy {
    Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::audit"
    }]}"#).unwrap()
}

#[tokio::test]
async fn merging_missing_and_uncached_policies_keeps_available_documents() {
    let (backend, _) = local_etcd();
    let ctx = Ctx::background();
    let doc = new_policy_doc(reports_policy());
    backend.save_iam_config(&ctx, &doc, &get_policy_doc_path("reports"), Vec::new()).await.unwrap();
    let store = initialized_store(backend);
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();

    let (names, combined) = store.merge_all_policies("audit,missing,reports").await.unwrap();
    assert_eq!(names, "audit,reports");
    assert_eq!(combined.statements.len(), 2);
    assert_eq!(store.get_policy_doc("reports").unwrap().policy, reports_policy());
    let (cached_names, cached) = store.merge_all_policies("audit,reports").await.unwrap();
    assert_eq!(cached_names, names);
    assert_eq!(cached, combined);
}

#[tokio::test]
async fn a_corrupt_policy_aborts_a_lazy_merge_without_caching_part_of_the_result() {
    let (backend, _) = local_etcd();
    let ctx = Ctx::background();
    let doc = new_policy_doc(reports_policy());
    backend.save_iam_config(&ctx, &doc, &get_policy_doc_path("available"), Vec::new()).await.unwrap();
    backend.client.put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();
    let store = initialized_store(backend);

    let error = store.merge_all_policies("available,damaged").await.unwrap_err();
    assert!(error.to_string().contains("load IAM policy \"damaged\""), "{error:#}");
    assert!(!store.rlock().iam_policy_docs_map.contains_key("available"));
    assert_eq!(store.merge_all_policies("available").await.unwrap().1, reports_policy());
}

#[tokio::test]
async fn deleting_a_mapped_custom_policy_is_refused_until_the_mapping_is_removed() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.policy_db_set(&ctx, key, "reports").await.unwrap();
    let error = store.delete_policy(&ctx, "reports", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::PolicyInUse));
    assert_eq!(store.get_policy_doc("reports").unwrap().policy, reports_policy());

    store.policy_db_set(&ctx, key, "").await.unwrap();
    store.delete_policy(&ctx, "reports", false).await.unwrap();
    store.delete_policy(&ctx, "reports", false).await.unwrap();
    assert!(store.revision_index().get(&get_policy_doc_path("reports")).deleted);
    assert!(store.get_policy_doc("reports").is_err());
}

#[tokio::test]
async fn a_policy_mapping_keeps_its_last_valid_value_until_a_removal_is_persisted() {
    let (backend, transport) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.policy_db_set(&ctx, key, "reports").await.unwrap();
    let error = store.policy_db_set(&ctx, key, "missing-policy").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
    assert_eq!(store.get_mapped_policy(key.name, false).0.policies, "reports");

    let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
    *transport.write_failure.lock().unwrap() = Some((
        format!("tenant/{path}").into_bytes(), std::io::ErrorKind::ConnectionReset,
    ));
    let error = store.policy_db_set(&ctx, key, "").await.unwrap_err();
    assert!(error.to_string().contains("connection reset"));
    assert_eq!(store.get_mapped_policy(key.name, false).0.policies, "reports");
    assert!(!store.revision_index().get(&path).deleted);

    store.policy_db_set(&ctx, key, "").await.unwrap();
    assert!(!store.get_mapped_policy(key.name, false).1);
    assert!(store.revision_index().get(&path).deleted);
}

#[tokio::test]
async fn deleting_a_builtin_override_restores_its_native_definition() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let native = &DEFAULT_POLICIES.iter().find(|policy| policy.name == "readonly").unwrap().definition;
    store.load_iam_cache(&ctx, true).await.unwrap();
    assert_eq!(&store.get_policy_doc("readonly").unwrap().policy, native);
    let override_policy = audit_policy();
    store.set_policy(&ctx, "readonly", override_policy.clone()).await.unwrap();
    assert_eq!(store.get_policy_doc("readonly").unwrap().policy, override_policy);

    store.delete_policy(&ctx, "readonly", false).await.unwrap();
    assert_eq!(&store.get_policy_doc("readonly").unwrap().policy, native);
    store.policy_notification_handler(&ctx, "readonly").await.unwrap();
    assert_eq!(&store.get_policy_doc("readonly").unwrap().policy, native);
}

#[tokio::test]
async fn bucket_user_listing_combines_direct_and_group_policies_for_regular_users() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "report-team", vec!["reader".into()]).await.unwrap();
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let user = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    let group = MappedPolicyKey { name: "report-team", user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, user, "audit").await.unwrap();
    store.policy_db_set(&ctx, group, "reports").await.unwrap();

    let users = store.get_bucket_users("reports").unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users["reader"].policy_name, "reports");
    assert_eq!(users["reader"].member_of, ["report-team"]);
    assert!(store.get_bucket_users("unrelated").unwrap().is_empty());
    assert_eq!(store.get_users().keys().collect::<Vec<_>>(), ["reader"]);
}

#[tokio::test]
async fn a_delayed_policy_deletion_notice_preserves_other_user_and_group_policy_assignments() {
    let (writer, peer) = super::cache_notifications::peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    for key in [
        MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false },
        MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true },
    ] {
        writer.policy_db_set(&ctx, key, "audit,reports").await.unwrap();
    }
    peer.load_iam_cache(&ctx, true).await.unwrap();
    let origin = Timestamp::now() + std::time::Duration::from_secs(1);
    writer.delete_policy(&with_iam_replication_time(&ctx, origin), "reports", false).await.unwrap();
    peer.delete_policy(&ctx, "reports", true).await.unwrap();

    assert_eq!(peer.get_user_info("reader").await.unwrap().policy_name, "audit");
    assert_eq!(peer.get_group_description("readers").await.unwrap().policy, "audit");
    assert!(s3lite_errkit::has(&peer.get_policy_doc("reports").err().unwrap(), &IamError::NoSuchPolicy));
    assert_eq!(peer.get_policy_doc("audit").unwrap().policy, audit_policy());
}

#[tokio::test]
async fn an_ldap_policy_removal_also_tombstones_the_legacy_regular_user_mapping() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let name = "uid=reader,dc=example";
    let legacy = MappedPolicyKey { name, user_type: REG_USER, is_group: false };
    let current = MappedPolicyKey { user_type: STS_USER, ..legacy };
    store.policy_db_set(&ctx, legacy, "reports").await.unwrap();
    store.policy_db_set(&ctx, current, "reports").await.unwrap();

    store.policy_db_set(&ctx, current, "").await.unwrap();
    for key in [legacy, current] {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        assert!(store.revision_index().get(&path).deleted);
        let loaded = MappedPolicyMap::new();
        let error = store.load_mapped_policy(&ctx, key, &loaded).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
    }
}

#[tokio::test]
async fn directory_user_info_reads_a_parent_mapping_before_the_peer_receives_its_notification() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let peer_backend = new_iam_etcd_store(backend.client.clone(), backend.users_sys_type.clone(), backend.auth);
    let writer = initialized_store(backend);
    let peer = initialized_store(peer_backend);
    let ctx = Ctx::background();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let name = "uid=notified-later,dc=example";
    let key = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
    let missing = peer.get_user_info(name).await.err().unwrap();
    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchUser));

    writer.policy_db_set(&ctx, key, "reports").await.unwrap();
    assert!(!peer.rlock().iam_sts_policy_map.contains_key(name));
    let loaded = peer.get_user_info(name).await.unwrap();
    assert_eq!(loaded.policy_name, "reports");
    assert!(loaded.member_of.is_empty());
    assert_eq!(peer.rlock().iam_sts_policy_map.get(name).unwrap().updated_at, loaded.updated_at);

    writer.policy_db_set(&ctx, key, "").await.unwrap();
    peer.policy_mapping_notification_handler(&ctx, name, false, STS_USER).await.unwrap();
    assert!(!peer.rlock().iam_sts_policy_map.contains_key(name));
}

#[tokio::test]
async fn attaching_a_directory_policy_preserves_a_second_nodes_persisted_assignment() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let peer_backend = new_iam_etcd_store(backend.client.clone(), backend.users_sys_type.clone(), backend.auth);
    let writer = initialized_store(backend);
    let peer = initialized_store(peer_backend);
    let ctx = Ctx::background();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    peer.load_iam_cache(&ctx, true).await.unwrap();
    let name = "uid=reader,dc=example";
    let key = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "audit").await.unwrap();
    assert!(!peer.rlock().iam_sts_policy_map.contains_key(name));

    let (_, attached, mut all) = peer.policy_db_update(&ctx, key, vec!["reports".into()], true).await.unwrap();
    all.sort();
    assert_eq!(attached, ["reports"]);
    assert_eq!(all, ["audit", "reports"]);
    let mut loaded = new_mapped_policy("");
    let path = get_mapped_policy_path(name, STS_USER, false);
    writer.load_iam_config(&ctx, &mut loaded, &path).await.unwrap();
    let mut policies = loaded.to_slice();
    policies.sort();
    assert_eq!(policies, all);
}

#[tokio::test]
async fn updating_a_named_policy_preserves_its_original_creation_date_and_reads_the_new_definition() {
    let (backend, storage) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let created = store.get_policy_doc("audit").unwrap().create_date;
    let path = get_policy_doc_path("audit");
    *storage.write_failure.lock().unwrap() = Some((
        format!("tenant/{path}").into_bytes(), std::io::ErrorKind::ConnectionReset,
    ));
    let error = store.set_policy(&ctx, "audit", reports_policy()).await.unwrap_err();
    assert!(error.to_string().contains("connection reset"));
    assert_eq!(store.get_policy_doc("audit").unwrap().policy, audit_policy());

    store.set_policy(&ctx, "audit", reports_policy()).await.unwrap();
    let updated = store.get_policy_doc(" audit ").unwrap();
    assert_eq!(updated.create_date, created);
    assert_eq!(updated.policy, reports_policy());
    assert!(!updated.update_date.is_before(&created));
    let listed = store.list_cached_policy_docs(&ctx, "reports").await.unwrap();
    assert_eq!(listed["audit"].policy, reports_policy());
}
