use s3lite_iam_store::{IamRevisionError, with_iam_replication_time};
use s3lite_types::reloc::iam::{REG_USER, get_group_info_path, get_mapped_policy_path};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use super::credential_workflows::add_reader;
use super::store_workflows::initialized_store;
use s3lite_rt::singleflight::Group;
use s3lite_time::Timestamp;

// A policy lookup reads one mapping and a membership change writes one group
// record. When storage fails, the caller must say so instead of answering from
// a cache that never learned about the change.

fn tenant_key(path: &str) -> Vec<u8> {
    format!("tenant/{path}").into_bytes()
}

// The etcd client reports a broken connection in its own words; what matters
// here is that the caller sees an error at all instead of an empty answer.
fn assert_storage_failure(error: &anyhow::Error) {
    assert!(error.to_string().contains("connection reset"), "the storage failure must reach the caller: {error:#}");
}

#[tokio::test]
async fn the_policies_of_a_user_are_not_reported_when_its_mapping_cannot_be_read() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);

    let mapping = get_mapped_policy_path("reader", REG_USER, false);
    *backend.read_failure.lock().unwrap() = Some((tenant_key(&mapping), std::io::ErrorKind::ConnectionReset));
    let error = store.policy_db_get("reader", &[]).await.unwrap_err();

    assert_storage_failure(&error);
    assert!(store.rlock().iam_user_policy_map.is_empty(), "a failed read must not invent a mapping");
    assert!(store.policy_db_get("reader", &[]).await.unwrap().is_empty(), "the same lookup answers once storage works again");
}

#[tokio::test]
async fn the_policies_of_the_groups_of_a_user_are_not_reported_when_a_group_mapping_cannot_be_read() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);

    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    // The store must know the group: in the internal IDP mode a group it does not know grants no policy,
    // so its mapping is never read (policy_db_get_groups).
    store.add_users_to_group(&ctx, "auditors", vec!["reader".to_owned()]).await.unwrap();
    let mapping = get_mapped_policy_path("auditors", REG_USER, true);
    *backend.read_failure.lock().unwrap() = Some((tenant_key(&mapping), std::io::ErrorKind::ConnectionReset));
    let error = store.policy_db_get("reader", &["auditors".to_owned()]).await.unwrap_err();

    assert_storage_failure(&error);
    assert!(store.rlock().iam_group_policy_map.is_empty(), "a failed read must not invent a group mapping");
    assert!(store.policy_db_get("reader", &["auditors".to_owned()]).await.unwrap().is_empty(), "the same lookup answers once storage works again");
}

#[tokio::test]
async fn a_shared_policy_lookup_hands_the_storage_failure_to_the_caller() {
    let (storage, backend) = local_etcd();
    let mut store = initialized_store(storage);
    store.policy = Some(Arc::new(Group::new()));

    let mapping = get_mapped_policy_path("reader", REG_USER, false);
    *backend.read_failure.lock().unwrap() = Some((tenant_key(&mapping), std::io::ErrorKind::ConnectionReset));
    let error = store.policy_db_get("reader", &[]).await.unwrap_err();

    assert_storage_failure(&error);
    assert!(store.policy_db_get("reader", &[]).await.unwrap().is_empty(), "the shared lookup must not keep the failure after storage recovers");
}

#[tokio::test]
async fn a_group_membership_write_that_fails_leaves_no_group_and_no_membership() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;

    *backend.write_failure.lock().unwrap() = Some((tenant_key(&get_group_info_path("readers")), std::io::ErrorKind::ConnectionReset));
    let error = store.add_users_to_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap_err();

    assert_storage_failure(&error);
    assert!(store.rlock().iam_groups_map.get("readers").is_none());
    assert!(store.rlock().iam_user_group_memberships.get("reader").is_none(), "the membership cache must not claim a group that was never saved");

    store.load_iam_cache(&ctx, false).await.unwrap();
    let missing = store.get_group_description("readers").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchGroup));

    store.add_users_to_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap();
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"], "the same call works once storage answers");
}

#[tokio::test]
async fn a_member_removal_that_cannot_be_saved_keeps_the_member_in_the_group() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap();

    *backend.write_failure.lock().unwrap() = Some((tenant_key(&get_group_info_path("readers")), std::io::ErrorKind::ConnectionReset));
    let error = store.remove_users_from_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap_err();

    assert_storage_failure(&error);
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"]);

    let mut persisted = HashMap::new();
    store.load_group(&ctx, "readers", &mut persisted).await.unwrap();
    assert_eq!(persisted["readers"].members, ["reader"], "storage still holds the member");

    store.remove_users_from_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap();
    assert!(store.get_group_description("readers").await.unwrap().members.is_empty(), "the same call works once storage answers");
}

#[tokio::test]
async fn a_replicated_group_add_behind_the_stored_revision_is_refused() {
    let (storage, _) = local_etcd();
    let store = initialized_store(storage);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "readers", vec!["reader".to_owned()]).await.unwrap();

    let earlier = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let error = store.add_users_to_group(&earlier, "readers", vec!["reader".to_owned()]).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"], "the refused event changed nothing");
}

#[tokio::test]
async fn a_member_the_store_does_not_know_is_refused_before_the_group_is_written() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);
    let ctx = Ctx::background();

    let error = store.add_users_to_group(&ctx, "readers", vec!["ghost".to_owned()]).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    assert_eq!(backend.writes.load(Ordering::Relaxed), 0, "no group record was written");
    assert!(store.rlock().iam_groups_map.get("readers").is_none());
}