use super::administration_tests::{get_report, report_policy};
use super::test_support::stored_iam_for;
use crate::*;
use serde_json::json;
use s3lite_ctx::Ctx;

// The root account holds a policy of its own, so a batch decision that leaked its
// mappings would be visible as an extra statement.
async fn store_with_a_root_policy() -> IAMSys {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    let root = MappedPolicyKey { name: "unit-root", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, root, "read-reports").await.unwrap();
    let reader = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, reader, "read-reports").await.unwrap();
    iam
}

#[tokio::test]
async fn a_batch_job_submitted_by_the_root_evaluates_no_mapped_policy_of_its_own_account() {
    let iam = store_with_a_root_policy().await;
    let ctx = Ctx::background();
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    let args = get_report("unit-root", "reports");
    let principal = BatchJobPrincipal {
        typ: BATCH_SUBMITTER_ROOT.to_owned(),
        access_key: "unit-root".to_owned(),
        parent_user: "unit-root".to_owned(),
        ..Default::default()
    };

    let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();

    assert!(mapped.unwrap().statements.is_empty(), "the root submitter never carries its own mappings");
    assert!(session.is_none());
    // The same account as an ordinary principal does carry them, so the emptiness above is the short circuit.
    let ordinary = BatchJobPrincipal { access_key: "unit-root".to_owned(), ..Default::default() };
    let (mapped, _) = batch.batch_local_policies(&ordinary, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()));
}

#[tokio::test]
async fn a_session_issued_by_the_root_account_carries_neither_the_root_nor_a_claimed_policy() {
    let iam = store_with_a_root_policy().await;
    let ctx = Ctx::background();
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    let claim = iam.iam_policy_claim_name_open_id();
    let mut args = get_report("daemon-session", "reports");
    args.claims.insert(claim.clone(), json!("read-reports"));
    let principal = BatchJobPrincipal {
        access_key: "daemon-session".to_owned(),
        parent_user: "unit-root".to_owned(),
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };

    let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();

    assert!(mapped.unwrap().statements.is_empty(), "a session of the root account inherits nothing");
    assert!(session.is_none());
    // The identical session under a non-root parent does inherit the mapped policy.
    let under_reader = BatchJobPrincipal { parent_user: "report-reader".to_owned(), ..principal };
    let (mapped, _) = batch.batch_local_policies(&under_reader, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()));
}

#[tokio::test]
async fn an_openid_session_policy_claim_applies_only_when_the_parent_has_no_mapping() {
    let iam = store_with_a_root_policy().await;
    let ctx = Ctx::background();
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    let claim = iam.iam_policy_claim_name_open_id();
    let mut args = get_report("directory-subject", "reports");
    args.claims.insert(claim.clone(), json!("read-reports"));
    let claimed = BatchJobPrincipal {
        access_key: "directory-subject".to_owned(),
        parent_user: "directory-subject".to_owned(),
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };

    let (mapped, _) = batch.batch_local_policies(&claimed, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()), "nothing is mapped, so the claimed policy applies");

    // A session without any policy claim asks for nothing beyond the mapping.
    let plain_args = get_report("directory-subject", "reports");
    let plain = BatchJobPrincipal { claims: plain_args.claims.clone(), ..claimed };
    let (mapped, _) = batch.batch_local_policies(&plain, &plain_args, true, Some(&*snapshot)).await.unwrap();
    assert!(mapped.unwrap().statements.is_empty());
}
