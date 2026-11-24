//! IAM over an etcd that fails one call at a time: whichever call of the administrator's work fails, the store answers with
//! the error and the cache and the etcd are still usable for the next call.
use crate::common::*;
use crate::memory_etcd::MemoryEtcd;
use crate::server::TestServer;
use s3lite_services::cmd::*;
use std::sync::Arc;

fn mapping(name: &str, is_group: bool) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group }
}

/// What an administrator does to the IAM data: nothing may panic or hang, whatever fails on the way.
async fn churn(iam: &Arc<IAMSys>, round: usize) {
    let ctx = ctx();
    let (policy, user, group, account) = (format!("p{round}"), format!("u{round}"), format!("g{round}"), format!("sa{round}"));
    let _ = iam.set_policy(&ctx, &policy, policy_of(READ_DATA_POLICY)).await;
    let _ = iam.create_user(&ctx, &user, user_request("churn-secret-key")).await;
    let _ = iam.add_users_to_group(&ctx, &group, vec![user.clone()]).await;
    let _ = iam.policy_db_set(&ctx, mapping(&user, false), &policy).await;
    let _ = iam.policy_db_set(&ctx, mapping(&group, true), &policy).await;
    let _ = iam.new_service_account(&ctx, &user, Vec::new(), NewServiceAccountOpts { access_key: account.clone(), secret_key: format!("{account}-secret-key"), ..Default::default() }).await;
    let _ = iam.load(&ctx, false).await;
    let _ = iam.check_key(&ctx, &user).await;
    let _ = iam.delete_service_account(&ctx, &account, true).await;
    let _ = iam.remove_users_from_group(&ctx, &group, vec![user.clone()]).await;
    let _ = iam.delete_user(&ctx, &user, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_etcd_that_fails_one_call_at_a_time_does_not_break_the_iam_store() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-sweep", &etcd).await;
    let iam = server.iam();
    let mut round = 0;
    let calls_before = etcd.calls();
    churn(&iam, round).await;
    let total = etcd.calls() - calls_before;
    assert!(total > 20, "the work makes calls: {total}");
    for nth in 0..total + 8 {
        round += 1;
        let start = etcd.calls();
        etcd.fail_call_in(nth);
        churn(&iam, round).await;
        // an armed failure that no call met is left behind: later calls are not to fail
        etcd.recover();
        if etcd.calls() - start <= nth {
            break;
        }
    }
    iam.load(&ctx(), false).await.expect("the store loads again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_in_the_etcd_that_the_kms_cannot_open_are_damaged_ones_and_stop_the_loads_that_read_them() {
    use crate::server::Setup;
    use std::collections::HashMap;
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_with("etcd-kms-damaged", Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), kms: true, ..Default::default() }).await;
    let (iam, ctx) = (server.iam(), ctx());
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let sealed = etcd.value("s3lite/config/iam/policies/read-data/policy.json").expect("the policy is stored");
    assert!(std::str::from_utf8(&sealed).is_err(), "what the KMS seals is no text");

    // the records are overwritten with bytes that no KMS key opens
    for key in ["s3lite/config/iam/policies/read-data/policy.json", "s3lite/config/iam/users/alice/identity.json"] {
        etcd.write(key, &[0xff, 0xfe, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05]);
    }
    let store = iam.store();
    let api = &store.iam_storage_api;
    assert!(api.load_policy_doc(&ctx, "read-data", &mut HashMap::new()).await.is_err());
    assert!(api.load_policy_docs(&ctx, &mut HashMap::new()).await.is_err());
    assert!(api.load_user(&ctx, "alice", REG_USER, &mut HashMap::new()).await.is_err());
    assert!(api.load_users(&ctx, REG_USER, &mut HashMap::new()).await.is_err());
}
