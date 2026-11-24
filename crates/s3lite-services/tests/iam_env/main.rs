//! The IAM store under settings that come from the environment of the process (which no other test may see: this binary has
//! its own process).
#![allow(dead_code)]
#[path = "../iam_locks_listing/memory_etcd.rs"]
mod memory_etcd;
#[path = "../iam_locks_listing/server.rs"]
mod server;
#[path = "../iam_locks_listing/common.rs"]
mod common;
#[path = "../iam_sweeps/scenarios.rs"]
mod scenarios;

use crate::scenarios::{directory_config_line, populate_directory};
use crate::server::{Setup, TestServer};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_access_key_of_a_directory_service_account_is_loaded_with_the_groups_of_its_parent_when_the_refresh_is_on() {
    s3lite_kernel::pkg::envname::override_var("_S3LITE_IAM_GROUP_REFRESH", Some("on"));
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![directory_config_line(&directory.addr())], ..Default::default() };
    let server = TestServer::start_with("iam-env-directory", setup).await;
    let (iam, ctx) = (server.iam(), Ctx::background());
    populate_directory(&iam).await;
    let options = NewServiceAccountOpts { access_key: "ldapsvc1".into(), secret_key: "ldapsvc1-secret".into(), ..Default::default() };
    iam.new_service_account(&ctx, ALICE, Vec::new(), options).await.expect("a service account of a directory user");
    let store = iam.store();
    store.iam_storage_api.cache_lock().write().iam_users_map.remove("ldapsvc1");
    assert!(!store.get_user("ldapsvc1").1, "the cache lost the account");

    store.load_user_by_access_key(&ctx, "ldapsvc1").await.expect("the account is loaded from its storage");

    assert!(store.get_user("ldapsvc1").1);
}
