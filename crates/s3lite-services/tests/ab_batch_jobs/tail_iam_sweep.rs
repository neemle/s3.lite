//! The IAM store over drives that fail from any call on: whichever call of the administrator's work meets the failure, the
//! store answers with the error and loads again when the drives are back.
use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{ACCOUNT_ENABLED, AddOrUpdateUserReq};
use s3lite_services::pkg::policy;
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

const READ_DATA: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/*"]}]}"#;

fn mapping(name: &str, is_group: bool) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group }
}

/// What an administrator does to the IAM data: nothing may panic or hang, whatever fails on the way.
async fn churn(iam: &Arc<IAMSys>, round: usize) {
    let ctx = Ctx::background();
    let (policy_name, user, group, account) = (format!("p{round}"), format!("u{round}"), format!("g{round}"), format!("sa{round}"));
    let request = AddOrUpdateUserReq { secret_key: "churn-secret-key".into(), policy: String::new(), status: ACCOUNT_ENABLED };
    let _ = iam.set_policy(&ctx, &policy_name, policy::parse_config(std::io::Cursor::new(READ_DATA.as_bytes().to_vec())).expect("policy")).await;
    let _ = iam.create_user(&ctx, &user, request).await;
    let _ = iam.add_users_to_group(&ctx, &group, vec![user.clone()]).await;
    let _ = iam.policy_db_set(&ctx, mapping(&user, false), &policy_name).await;
    let _ = iam.policy_db_set(&ctx, mapping(&group, true), &policy_name).await;
    let _ = iam.new_service_account(&ctx, &user, Vec::new(), NewServiceAccountOpts { access_key: account.clone(), secret_key: format!("{account}-secret-key"), ..Default::default() }).await;
    let _ = iam.load(&ctx, false).await;
    let _ = iam.check_key(&ctx, &user).await;
    let _ = iam.delete_service_account(&ctx, &account, true).await;
    let _ = iam.remove_users_from_group(&ctx, &group, vec![user.clone()]).await;
    let _ = iam.delete_user(&ctx, &user, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_fail_from_any_call_on_do_not_break_the_iam_store() {
    let (server, faults) = TestServer::start_faulty("tail-iam-sweep").await;
    let iam = s3lite_services::cmd::iam_system(&server.app.iam);
    for nth in 0..96 {
        faults.clear();
        fail_from(&faults, [Op::ReadXl, Op::ReadAll, Op::RenameData, Op::DeleteVersion, Op::ReadVersion, Op::WriteAll][nth % 6], nth / 6);
        churn(&iam, nth).await;
        faults.clear();
    }
    iam.load(&Ctx::background(), false).await.expect("the store loads again when the drives are back");
}
