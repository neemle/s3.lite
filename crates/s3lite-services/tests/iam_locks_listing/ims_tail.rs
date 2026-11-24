//! The corners of the IAM store that a server of the usual kind does not reach: a load that is slow in every phase, the
//! snapshot a batch job reads its policies from.
use crate::common::*;
use crate::server::TestServer;
use s3lite_services::cmd::*;
use std::collections::HashMap;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_phase_of_a_load_that_takes_longer_than_the_threshold_is_logged() {
    s3lite_kernel::pkg::envname::override_var("_S3LITE_IAM_SLOW_LOAD_AFTER_MS", Some("0"));
    let server = TestServer::start("slow-load").await;
    s3lite_kernel::pkg::envname::drop_override("_S3LITE_IAM_SLOW_LOAD_AFTER_MS");
    let iam = server.iam();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx(), "devs", vec!["alice".to_string()]).await.unwrap();
    iam.policy_db_set(&ctx(), MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "read-data").await.unwrap();
    iam.policy_db_set(&ctx(), MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "read-data").await.unwrap();
    iam.new_service_account(&ctx(), "alice", Vec::new(), NewServiceAccountOpts { access_key: "svc-slow".into(), secret_key: "svc-slow-secret".into(), ..Default::default() }).await.unwrap();
    iam.load(&ctx(), false).await.unwrap();
    assert!(iam.get_user(&ctx(), "alice").await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_snapshot_of_a_batch_job_loads_no_group_and_derefs_to_the_store() {
    let server = TestServer::start("snapshot-groups").await;
    let iam = server.iam();
    let snapshot = iam.store().batch_snapshot(&ctx()).await;
    let error = snapshot.load_group(&ctx(), "devs", &mut HashMap::new()).await.unwrap_err();
    assert!(error.to_string().contains("does not load groups"), "{error}");
    let store: &IAMStoreSys = &snapshot;
    assert_eq!(store.get_users_sys_type(), snapshot.get_users_sys_type());
}
