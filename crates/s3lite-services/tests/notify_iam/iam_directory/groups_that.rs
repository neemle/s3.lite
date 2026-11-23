use s3lite_services::cmd::*;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types::SRSvcAccCreate;
use s3lite_services::internal::auth;
use s3lite_testkit::ldap_server::fake::{Dir, Op};
use s3lite_testkit::ldap_server::standard_directory;
use s3lite_testkit::ldap_server::standard_directory::{ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use std::time::Duration;
use crate::iam_directory::constants::{ADMINS, DEVS, STALE_GROUP};
use crate::iam_directory::directory_mappings::{directory_without_carol, etcd_with_directory_accounts, identity_line, mapped, start_refreshing_node};

async fn groups_of(iam: &IAMSys, access_key: &str) -> Option<Vec<String>> {
    let (identity, found) = iam.get_user(&ctx(), access_key).await;
    found.then(|| {
        let mut groups = identity.credentials.groups.clone();
        groups.sort();
        groups
    })
}

/// Waits until `condition` holds; the node does its routines on its own schedule.
async fn eventually<Condition, Pending>(what: &str, condition: Condition)
where
    Condition: Fn() -> Pending,
    Pending: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{what} did not happen within thirty seconds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_starts_drops_the_credentials_of_users_that_left_the_directory_and_refreshes_the_groups_of_the_others() {
    let (etcd, logins) = etcd_with_directory_accounts().await;
    let node = start_refreshing_node("dir-purge", &etcd, directory_without_carol()).await;
    let iam = node.server.iam();
    // a login is read into the memory of a node when it is looked up
    for key in [&logins.alice, &logins.erin, &logins.bob_as_service_account] {
        iam.get_user(&ctx(), key).await;
    }

    let refreshed = Some(vec![ADMINS.to_string(), DEVS.to_string()]);
    eventually("the groups of alice were refreshed from the directory", || async { groups_of(&iam, "svc-alice").await == refreshed }).await;
    eventually("the groups of the login of erin were refreshed too", || async { groups_of(&iam, &logins.erin).await == Some(Vec::new()) }).await;

    assert_eq!(groups_of(&iam, "svc-carol").await, None, "carol left the directory: her credentials are gone");
    assert!(groups_of(&iam, "svc-dave-empty-dn").await.is_some(), "a user that is still in the directory keeps its credentials, whatever its token names");
    assert_eq!(groups_of(&iam, "svc-alice-current").await, Some(vec![ADMINS.to_string(), DEVS.to_string()]), "the groups that did not change stay");
    assert_eq!(groups_of(&iam, "svc-bob-unnamed").await, Some(vec![STALE_GROUP.to_string()]), "a credential whose token does not name its user is not refreshed, and its user is still in the directory");
    assert_eq!(groups_of(&iam, "svc-outsider").await, Some(vec![STALE_GROUP.to_string()]), "a user outside the base DN of the directory is none of its business");
    assert_eq!(groups_of(&iam, "svc-local").await, Some(vec![STALE_GROUP.to_string()]), "neither is a user that is no DN");
    assert!(node.directory.binds().iter().any(|(dn, _)| dn == SVC_DN), "the node asked the directory as its lookup user");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_cannot_tell_who_is_gone_keeps_every_credential() {
    let (etcd, _) = etcd_with_directory_accounts().await;
    let directory = directory_without_carol().fail_search(ALICE, 0, 1);
    let node = start_refreshing_node("dir-purge-fails", &etcd, directory).await;
    let iam = node.server.iam();

    eventually("the directory was asked about the users", || async { node.directory.searches().iter().any(|search| matches!(search, Op::Search { base, scope: 0, .. } if base == ALICE)) }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert!(groups_of(&iam, "svc-carol").await.is_some(), "no credential is dropped on a doubt");
    assert!(groups_of(&iam, "svc-alice").await.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_cannot_list_groups_leaves_the_groups_of_the_credentials_as_they_were() {
    let (etcd, _) = etcd_with_directory_accounts().await;
    let directory = directory_without_carol().fail_search(GROUPS, 2, 1);
    let node = start_refreshing_node("dir-groups-fail", &etcd, directory).await;
    let iam = node.server.iam();

    eventually("the credentials of carol were dropped", || async { groups_of(&iam, "svc-carol").await.is_none() }).await;
    eventually("the groups were looked up", || async { node.directory.searches().iter().any(|search| matches!(search, Op::Search { base, scope: 2, .. } if base == GROUPS)) }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(groups_of(&iam, "svc-alice").await, Some(vec![STALE_GROUP.to_string()]), "the groups of alice stay");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_imported_mapping_is_keyed_by_the_normalized_dn_when_the_node_stored_it_under_another_spelling() {
    let etcd = MemoryEtcd::new();
    let legacy = "UID=Alice,OU=People,DC=Example,DC=Org";
    let legacy_key = format!("s3lite/config/iam/policydb/sts-users/{legacy}.json");
    etcd.write(&legacy_key, br#"{"version":1,"policy":"readonly","updatedAt":"2024-01-01T00:00:00Z"}"#);
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    let node = TestServer::start_with("dir-legacy", setup).await;
    let iam = node.iam();

    // a storage that is down cannot take the old mapping away, which does not stop the import
    etcd.fail_with("etcdserver: no leader");
    let mut users = HashMap::from([(legacy.to_string(), mapped("readwrite"))]);
    iam.normalize_ldap_mapping_import(&ctx(), false, &mut users).await.expect("the mapping is valid");
    assert_eq!(users.keys().cloned().collect::<Vec<_>>(), vec![ALICE.to_string()], "the mapping is under the normalized DN");
    assert!(!String::from_utf8_lossy(&etcd.value(&legacy_key).expect("the record")).contains("\"deleted\":true"), "the old mapping is still stored");

    etcd.recover();
    let mut users = HashMap::from([(legacy.to_string(), mapped("readwrite"))]);
    let skipped = iam.normalize_ldap_mapping_import(&ctx(), false, &mut users).await.expect("the mapping is valid");

    assert!(skipped.is_empty());
    assert_eq!(users[ALICE].policies, "readwrite");
    let stored = etcd.value(&legacy_key).expect("the record is still there");
    assert!(String::from_utf8_lossy(&stored).contains("\"deleted\":true"), "as a tombstone: the mapping under the old spelling is deleted: {}", String::from_utf8_lossy(&stored));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_whose_storage_fails_during_its_routines_keeps_what_it_has() {
    let (etcd, logins) = etcd_with_directory_accounts().await;
    let node = start_refreshing_node("dir-storage-down", &etcd, directory_without_carol()).await;
    let iam = node.server.iam();
    iam.get_user(&ctx(), &logins.alice).await;
    etcd.fail_with("etcdserver: no leader");

    eventually("the groups were looked up in the directory", || async { node.directory.searches().iter().any(|search| matches!(search, Op::Search { base, scope: 2, .. } if base == GROUPS)) }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert!(groups_of(&iam, "svc-carol").await.is_some(), "the credentials of the user that left could not be deleted");
    assert_eq!(groups_of(&iam, "svc-alice").await, Some(vec![STALE_GROUP.to_string()]), "and the groups could not be saved");
}
