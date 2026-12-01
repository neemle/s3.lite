use super::*;
use crate::iam_sys::test_support::app_with_memory_iam;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::{AuthCtx, AuthPorts, IAMSys, ObjRef, ReqHead};
use crate::iam_sys::NewServiceAccountOpts;
use http::{HeaderMap, Method};
use s3lite_ctx::Ctx;

fn report_request() -> (Ctx, ReqHead) {
    let request = ReqHead::new(
        &Method::GET, &"/reports/daily.csv".parse().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true,
    );
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let info = request_info(&ctx);
    info.set_bucket_name("reports".to_owned());
    info.set_object_name("daily.csv".to_owned());
    (ctx, request)
}

async fn reader_of_nothing(iam: &IAMSys, access_key: &str, secret: &str) {
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: secret.to_owned(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&Ctx::background(), access_key, request).await.unwrap();
}

#[tokio::test]
async fn the_root_account_itself_is_never_asked_for_a_grant_it_does_not_carry() {
    let (app, _iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = report_request();
    request_info(&ctx).set_cred((*auth.active_cred().read()).clone());

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "the root account is not denied for want of a policy it never had");
}

#[tokio::test]
async fn a_service_account_born_of_the_root_account_keeps_its_potential_grant() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let setup = Ctx::background();
    let options = NewServiceAccountOpts {
        access_key: "reports-replicator".to_owned(),
        secret_key: "unit-root-child-key".to_owned(),
        ..Default::default()
    };
    iam.new_service_account(&setup, "unit-root", Vec::new(), options).await.unwrap();
    let (identity, valid) = iam.check_key(&setup, "reports-replicator").await.unwrap();
    assert!(valid);

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "a child of the root account is treated as the root account for this");
}

#[tokio::test]
async fn an_unassigned_caller_that_owns_the_object_is_never_told_that_nothing_could_allow() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    reader_of_nothing(&iam, "report-reader", "unit-unowned-reader-key").await;
    let (identity, valid) = iam.check_key(&Ctx::background(), "report-reader").await.unwrap();
    assert!(valid);

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "without a grant and without ownership the action cannot be allowed");

    request_info(&ctx).set_owner(true);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "the owner of the object is never told that no policy could allow the action");
}
