use s3lite_iam_store::with_iam_replication_time;
use s3lite_iam_store::{CleanEntitiesQuery, IamCommittedCleanupError, with_iam_group_grants};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, REG_USER, STATUS_ENABLED, STS_USER, get_group_info_path, get_mapped_policy_path,
};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use super::cache_notifications::peers;
use super::credential_workflows::{add_reader, service_credentials};
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_iam_store::s3_client::pkg::set::create_string_set;
use s3lite_time::Timestamp;

#[tokio::test]
async fn group_mutations_reject_empty_names_and_invalid_members() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let error = store.add_users_to_group(&ctx, "", Vec::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.remove_users_from_group(&ctx, "", Vec::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.set_group_status(&ctx, "", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let error = store.set_group_status(&ctx, "missing-group", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));
    let error = store.remove_users_from_group(&ctx, "missing-group", Vec::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));

    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    let error = store.remove_users_from_group(&ctx, "readers", vec!["missing-reader".into()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    let error = store.remove_users_from_group(&ctx, "readers", vec!["service-key".into()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"]);
}

#[tokio::test]
async fn failed_group_mapping_cleanup_leaves_the_deletion_replayable() {
    let (backend, transport) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let group = "readers";
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    store.add_users_to_group(&ctx, group, Vec::new()).await.unwrap();
    let key = MappedPolicyKey { name: group, user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, key, "reports").await.unwrap();
    let group_path = get_group_info_path(group);
    let mapping_path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
    *transport.write_failure.lock().unwrap() = Some((
        format!("tenant/{mapping_path}").into_bytes(), std::io::ErrorKind::ConnectionReset,
    ));

    let error = store.remove_users_from_group(&ctx, group, Vec::new()).await.unwrap_err();
    let cleanup = error.downcast_ref::<IamCommittedCleanupError>().unwrap();
    assert!(!cleanup.retained);
    let deleted = store.revision_index().get(&group_path);
    assert!(deleted.deleted);
    assert!(!store.rlock().iam_groups_map.contains_key(group));
    assert!(!store.revision_index().get(&mapping_path).deleted);

    let replay = with_iam_replication_time(&ctx, deleted.revoked_before.clone());
    let boundary = store.remove_users_from_group(&replay, group, Vec::new()).await.unwrap();
    assert_eq!(boundary, deleted.revoked_before);
    assert!(store.revision_index().get(&mapping_path).deleted);
}

#[tokio::test]
async fn an_existing_group_policy_can_be_attached_and_detached_without_duplicates() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    let policies = || vec!["reports".to_owned()];
    let missing = store.policy_db_update(&ctx, key, policies(), true).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchGroup));
    store.add_users_to_group(&ctx, key.name, Vec::new()).await.unwrap();
    let (_, attached, all) = store.policy_db_update(&ctx, key, policies(), true).await.unwrap();
    assert_eq!(attached, ["reports"]);
    assert_eq!(all, ["reports"]);

    store.set_group_status(&ctx, key.name, false).await.unwrap();
    let disabled = store.policy_db_update(&ctx, key, policies(), false).await.unwrap_err();
    assert!(s3lite_errkit::has(&disabled, &IamError::GroupDisabled));
    store.set_group_status(&ctx, key.name, true).await.unwrap();
    let (_, detached, all) = store.policy_db_update(&ctx, key, policies(), false).await.unwrap();
    assert_eq!(detached, ["reports"]);
    assert!(all.is_empty());
    assert!(!store.get_mapped_policy(key.name, true).1);
    assert_eq!(store.list_cached_groups(&ctx).await.unwrap(), ["readers"]);
}

#[tokio::test]
async fn a_stale_peer_membership_removal_preserves_a_member_granted_on_another_node() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "first-reader").await;
    add_reader(&writer, &ctx, "second-reader").await;
    writer.add_users_to_group(&ctx, "readers", vec!["first-reader".into()]).await.unwrap();
    peer.load_iam_cache(&ctx, true).await.unwrap();
    writer.add_users_to_group(&ctx, "readers", vec!["second-reader".into()]).await.unwrap();

    peer.remove_users_from_group(&ctx, "readers", vec!["first-reader".into()]).await.unwrap();
    let mut persisted = HashMap::new();
    writer.load_group(&ctx, "readers", &mut persisted).await.unwrap();
    let group = &persisted["readers"];
    assert_eq!(group.members, ["second-reader"]);
    assert!(!group.member_grants.contains_key("first-reader"));
    assert!(group.member_grants.contains_key("second-reader"));
    assert_eq!(peer.get_group_description("readers").await.unwrap().members, ["second-reader"]);
}

#[tokio::test]
async fn a_peer_cannot_delete_a_group_that_gained_a_member_since_its_cache_reload() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    let group = "reviewers";
    add_reader(&writer, &ctx, "auditor").await;
    writer.add_users_to_group(&ctx, group, Vec::new()).await.unwrap();
    peer.load_iam_cache(&ctx, true).await.unwrap();
    assert!(peer.get_group_description(group).await.unwrap().members.is_empty());

    writer.add_users_to_group(&ctx, group, vec!["auditor".into()]).await.unwrap();
    let error = peer.remove_users_from_group(&ctx, group, Vec::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::GroupNotEmpty));
    assert!(!writer.revision_index().get(&get_group_info_path(group)).deleted);
    peer.group_notification_handler(&ctx, group).await.unwrap();
    assert_eq!(peer.get_group_description(group).await.unwrap().members, ["auditor"]);
}

#[tokio::test]
async fn ldap_policy_queries_include_directory_parents_even_without_an_individual_mapping() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    let group = "cn=auditors,dc=example";
    store.add_service_account(&ctx, service_credentials(parent)).await.unwrap();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: group, user_type: STS_USER, is_group: true };
    store.policy_db_update(&ctx, key, vec!["reports".into()], true).await.unwrap();

    let unmapped = store.get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(unmapped.get(parent).map(String::as_str), Some(""));
    assert_eq!(store.list_cached_groups(&ctx).await.unwrap(), [group]);
    assert_eq!(store.get_group_description(group).await.unwrap().policy, "reports");
    let query = CleanEntitiesQuery {
        users: HashMap::from([(parent.into(), Some(create_string_set([group])))]),
        groups: create_string_set([group]),
        policies: create_string_set(["reports"]),
    };
    let entities = store.list_policy_mappings(query, None, None, None).await;
    assert_eq!(entities.user_mappings[0].user, parent);
    assert_eq!(entities.group_mappings[0].group, group);
    assert_eq!(entities.policy_mappings[0].groups, [group]);
}

#[tokio::test]
async fn a_newer_peer_snapshot_does_not_replace_a_more_recent_membership_grant() {
    let (writer, stale_peer) = peers();
    let ctx = Ctx::background();
    let member = "reader";
    let group = "readers";
    let origin = |offset: i64| Timestamp::from_secs_nanos(1_700_000_000 + offset, 0);
    add_reader(&writer, &with_iam_replication_time(&ctx, origin(1)), member).await;
    let first = with_iam_replication_time(&ctx, origin(2));
    writer.add_users_to_group(&first, group, vec![member.into()]).await.unwrap();
    stale_peer.load_iam_cache(&ctx, true).await.unwrap();

    let grant = with_iam_replication_time(&ctx, origin(5));
    let grant = with_iam_group_grants(&grant, HashMap::from([(member.into(), origin(5))]));
    writer.add_users_to_group(&grant, group, vec![member.into()]).await.unwrap();
    let snapshot = with_iam_replication_time(&ctx, origin(10));
    let snapshot = with_iam_group_grants(&snapshot, HashMap::from([(member.into(), origin(2))]));
    stale_peer.add_users_to_group(&snapshot, group, vec![member.into()]).await.unwrap();

    let mut groups = HashMap::new();
    writer.load_group(&ctx, group, &mut groups).await.unwrap();
    assert_eq!(groups[group].members, [member]);
    assert_eq!(groups[group].updated_at, origin(10));
    assert_eq!(groups[group].member_grants[member], origin(5));
}

#[tokio::test]
async fn an_observer_can_describe_a_group_before_its_create_event_arrives() {
    let (writer, observer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    writer.policy_db_set(&ctx, key, "reports").await.unwrap();
    assert!(observer.list_groups(&ctx).await.unwrap().is_empty());

    let described = observer.get_group_description("readers").await.unwrap();
    assert_eq!(described.members, ["reader"]);
    assert_eq!(described.policy, "reports");
    assert_eq!(described.status, STATUS_ENABLED);
}

#[tokio::test]
async fn a_recreated_group_retains_members_and_a_mapping_granted_after_a_delayed_deletion() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    let origin = |offset: i64| Timestamp::from_secs_nanos(1_700_000_000 + offset, 0);
    let event = |offset| with_iam_replication_time(&ctx, origin(offset));
    add_reader(&store, &event(1), "reader").await;
    store.add_users_to_group(&event(10), "readers", vec!["reader".into()]).await.unwrap();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    store.policy_db_set(&event(11), key, "reports").await.unwrap();

    let boundary = store.remove_users_from_group(&event(5), key.name, Vec::new()).await.unwrap();
    assert_eq!(boundary, origin(5));
    let group = store.get_group_description(key.name).await.unwrap();
    assert_eq!(group.policy, "reports");
    assert_eq!(group.members, ["reader"]);
    let revision = store.revision_index().get(&get_group_info_path(key.name));
    assert!(!revision.deleted);
    assert_eq!(revision.revoked_before, origin(5));
    assert_eq!(store.list_groups(&ctx).await.unwrap(), ["readers"]);
}

#[tokio::test]
async fn directory_policy_queries_apply_the_user_filter_to_persisted_sts_mappings() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let accepted = "uid=reader,dc=example";
    let outside = "uid=reader,dc=other";
    for name in [accepted, outside] {
        let key = MappedPolicyKey { name, user_type: STS_USER, is_group: false };
        store.policy_db_set(&ctx, key, "reports").await.unwrap();
    }

    let external_scope = |name: &str| name.ends_with("dc=example");
    let listed = store.get_all_sts_user_mappings(Some(&external_scope)).await.unwrap();
    assert_eq!(listed, HashMap::from([(accepted.to_owned(), "reports".to_owned())]));
    let query = CleanEntitiesQuery {
        users: HashMap::from([(accepted.to_owned(), None), (outside.to_owned(), None)]),
        groups: create_string_set(std::iter::empty::<String>()),
        policies: create_string_set(["reports"]),
    };
    let result = store.list_policy_mappings(query, Some(&external_scope), None, None).await;
    assert_eq!(result.user_mappings.len(), 1);
    assert_eq!(result.user_mappings[0].user, accepted);
    assert_eq!(result.user_mappings[0].policies.as_ref().unwrap(), &["reports"]);
    assert_eq!(result.policy_mappings[0].users, [accepted]);
}

// A replicated member removal may reach a node that already deleted the group.
// The group need not exist there: the deletion is idempotent, and only a local
// one insists on it.
#[tokio::test]
async fn a_replicated_removal_from_a_group_that_is_already_gone_is_not_an_error() {
    let (backend, _) = local_etcd();
    let store = initialized_store(backend);
    let ctx = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(1_700_000_000, 0));

    store.remove_users_from_group(&ctx, "readers", Vec::new()).await.unwrap();

    assert!(store.list_cached_groups(&ctx).await.unwrap().is_empty(), "nothing was created by the deletion of an absent group");
}
