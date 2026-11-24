use s3lite_services::cmd::*;
use crate::common::ctx;
use crate::iam_directory::directory_mappings::identity_line;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, SVC_PW};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_directory_queries_of_a_node_whose_data_is_not_loaded_end_with_the_caller() {
    let etcd = MemoryEtcd::new();
    etcd.write("s3lite/config/iam/policies/broken/policy.json", b"{not json");
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    let node = TestServer::start_with("dir-not-loaded", setup).await;
    let iam = node.iam();
    let caller = ctx().child();
    caller.cancel();

    assert!(iam.list_ldap_users(&caller).await.is_err(), "the users cannot be listed before they are loaded");
    assert!(iam.query_ldap_policy_entities(&caller, Default::default()).await.is_err(), "nor the policy entities");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_of_the_directory_cannot_be_listed_while_the_storage_fails() {
    let etcd = MemoryEtcd::new();
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    let node = TestServer::start_with("dir-storage-fails", setup).await;
    let iam = node.iam();
    etcd.fail_with("etcdserver: no leader");

    assert!(iam.list_ldap_users(&ctx()).await.is_err());
}
