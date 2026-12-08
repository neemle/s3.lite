use super::administration_tests::{add_reader, report_policy};
use super::test_support::stored_iam_for;
use crate::*;
use s3lite_ctx::Ctx;

async fn reader_in_a_group() -> IAMSys {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false }, "read-reports").await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "auditors", user_type: REG_USER, is_group: true }, "read-reports").await.unwrap();
    iam.add_users_to_group(&ctx, "auditors", vec!["report-reader".to_owned()]).await.unwrap();
    iam
}

#[tokio::test]
async fn a_builtin_entity_query_asks_the_store_for_the_groups_of_every_named_user() {
    let iam = reader_in_a_group().await;
    let ctx = Ctx::background();
    let queries: &dyn PolicyEntityQueries = &iam;
    let query = admin_types::PolicyEntitiesQuery {
        users: vec!["report-reader".to_owned(), "departed".to_owned()],
        ..Default::default()
    };

    let result = queries.query_policy_entities(&ctx, query).await.unwrap();

    let reader = result.user_mappings.iter().find(|item| item.user == "report-reader").unwrap();
    assert_eq!(reader.policies.as_ref().unwrap(), &["read-reports".to_owned()]);
    assert_eq!(reader.member_of_mappings.as_ref().unwrap()[0].group, "auditors",
        "only the stored record can say that the reader belongs to auditors");
    assert!(result.user_mappings.iter().all(|item| item.user != "departed"),
        "an unknown user has neither policies nor groups to report");
}
