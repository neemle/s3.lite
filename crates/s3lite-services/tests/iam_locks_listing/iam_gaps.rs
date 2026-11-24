//! Corners of the IAM system that no request reaches: the mappings of an unread request, and an IAM system whose store is not set yet.
use crate::common::ctx;
use crate::server::TestServer;
use s3lite_services::cmd::*;
use std::collections::HashMap;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mappings_of_an_unread_request_name_no_policy_and_no_group() {
    let server = TestServer::start("iam-gaps-unread").await;
    let loader = UnreadTagMappings { iam_store_sys: server.iam().store() };
    let key = MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false };

    let policy = loader.load_mapped_policy(&ctx(), key, &s3lite_types::reloc::iam::MappedPolicyMap::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&policy, &IamError::NoSuchPolicy), "{policy:#}");
    let group = loader.load_group(&ctx(), "devs", &mut HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&group, &IamError::NoSuchGroup), "{group:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_account_is_not_read_before_the_store_of_the_iam_system_is_set() {
    let server = TestServer::start("iam-gaps-idle").await;
    let idle = new_iam_sys_with(AuthCtx::of(server.app));

    assert!(idle.get_temporary_account(&ctx(), "session-1").await.is_err());
}
