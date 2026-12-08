use super::test_support::{local_iam, stored_iam_for};
use crate::internal::auth;
use crate::pkg::policy;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use serde_json::{Map, json};

pub(super) fn report_policy() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::reports"}
    ]}"#).unwrap()
}

fn user_request(secret: &str) -> admin_types::AddOrUpdateUserReq {
    admin_types::AddOrUpdateUserReq {
        secret_key: secret.to_owned(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }
}

pub(super) async fn add_reader(iam: &IAMSys, ctx: &Ctx) {
    let admin: &dyn UserAdministration = iam;
    admin.create_user(ctx, "report-reader", user_request("unit-report-reader-key")).await.unwrap();
}

pub(super) fn get_report(user: &str, bucket: &str) -> policy::Args {
    policy::Args {
        account_name: user.to_owned(),
        action: policy::GET_OBJECT_ACTION,
        bucket_name: bucket.to_owned(),
        object_name: "daily.csv".to_owned(),
        ..Default::default()
    }
}

#[tokio::test]
async fn user_administration_enforces_credential_lengths_before_persisting() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let admin: &dyn UserAdministration = &iam;
    let error = admin.create_user(&ctx, "x", user_request("unit-report-reader-key")).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &auth::CredentialError::InvalidAccessKeyLength));
    let error = admin.create_user(&ctx, "report=reader", user_request("unit-report-reader-key")).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &auth::CredentialError::ContainsReservedChars));
    let error = admin.create_user(&ctx, "report-reader", user_request("short")).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &auth::CredentialError::InvalidSecretKeyLength));
    assert!(admin.list_users(&ctx).await.unwrap().is_empty());

    add_reader(&iam, &ctx).await;
    admin.set_user_status(&ctx, "report-reader", admin_types::ACCOUNT_DISABLED).await.unwrap();
    assert_eq!(admin.get_user_info(&ctx, "report-reader").await.unwrap().status, admin_types::ACCOUNT_DISABLED);
    assert!(!iam.check_key(&ctx, "report-reader").await.unwrap().1);
    admin.delete_user(&ctx, "report-reader", true).await.unwrap();
    assert!(admin.list_users(&ctx).await.unwrap().is_empty());
}

#[tokio::test]
async fn service_account_creation_rejects_incomplete_key_pairs_and_parent_key_reuse() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let parent = "report-reader";

    let missing_secret = NewServiceAccountOpts { access_key: "audit-service".into(), ..Default::default() };
    let error = iam.new_service_account(&ctx, parent, Vec::new(), missing_secret).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &auth::CredentialError::NoSecretKeyWithAccessKey));
    let missing_access = NewServiceAccountOpts { secret_key: "unit-audit-secret".into(), ..Default::default() };
    let error = iam.new_service_account(&ctx, parent, Vec::new(), missing_access).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &auth::CredentialError::NoAccessKeyWithSecretKey));
    let same_as_parent = NewServiceAccountOpts { access_key: parent.into(), secret_key: "unit-audit-secret".into(), ..Default::default() };
    let error = iam.new_service_account(&ctx, parent, Vec::new(), same_as_parent).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    let reserved = NewServiceAccountOpts {
        access_key: SITE_REPLICATOR_SVC_ACC.into(),
        secret_key: "unit-audit-secret".into(),
        ..Default::default()
    };
    let error = iam.new_service_account(&ctx, parent, Vec::new(), reserved).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    assert!(iam.list_service_accounts(&ctx, parent).await.unwrap().is_empty());
}

#[tokio::test]
async fn service_account_creation_persists_disabled_status_and_rejects_an_unknown_status() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let options = |status: &str| NewServiceAccountOpts {
        access_key: "audit-service".into(),
        secret_key: "unit-audit-secret".into(),
        status: status.into(),
        ..Default::default()
    };
    let invalid = iam.new_service_account(&ctx, "report-reader", Vec::new(), options("paused")).await.err().unwrap();
    assert!(s3lite_errkit::has(&invalid, &RequestError::InvalidArgument));
    assert!(iam.list_service_accounts(&ctx, "report-reader").await.unwrap().is_empty());

    let (created, _) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options(&admin_types::ACCOUNT_DISABLED.to_string())).await.unwrap();
    assert_eq!(created.status, auth::ACCOUNT_OFF);
    assert!(!iam.check_key(&ctx, &created.access_key).await.unwrap().1);
    let accounts = iam.list_service_accounts(&ctx, "report-reader").await.unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].status, auth::ACCOUNT_OFF);
}

#[tokio::test]
async fn a_regular_key_is_not_a_derived_account_when_looked_up_through_the_admin_wrapper() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;

    let temporary = iam.get_temporary_account(&ctx, "report-reader").await.err().unwrap();
    let service = iam.get_service_account_identity(&ctx, "report-reader").await.err().unwrap();
    assert!(
        s3lite_errkit::has(&temporary, &IamError::NoSuchTempAccount) && s3lite_errkit::has(&service, &IamError::NoSuchServiceAccount),
        "temporary account: {temporary:#}, service account: {service:#}",
    );
    assert!(iam.check_key(&ctx, "report-reader").await.unwrap().1);
}

#[tokio::test]
async fn group_administration_persists_status_and_requires_members_to_be_removed_first() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let groups: &dyn GroupAdministration = &iam;
    add_reader(&iam, &ctx).await;
    let error = groups.add_users_to_group(&ctx, "reports,auditors", vec!["report-reader".into()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::GroupNameContainsReservedChars));
    groups.add_users_to_group(&ctx, "report-team", vec!["report-reader".into()]).await.unwrap();
    assert_eq!(groups.list_groups(&ctx).await.unwrap(), ["report-team"]);
    let (_, deletion) = groups.remove_users_from_group(&ctx, "report-team", Vec::new()).await;
    assert!(s3lite_errkit::has(&deletion.unwrap_err(), &IamError::GroupNotEmpty));

    groups.set_group_status(&ctx, "report-team", false).await.unwrap();
    assert_eq!(groups.get_group_description("report-team").await.unwrap().status, STATUS_DISABLED);
    let (_, removal) = groups.remove_users_from_group(&ctx, "report-team", vec!["report-reader".into()]).await;
    removal.unwrap();
    assert!(groups.get_group_description("report-team").await.unwrap().members.is_empty());
    let (_, deletion) = groups.remove_users_from_group(&ctx, "report-team", Vec::new()).await;
    deletion.unwrap();
    assert!(groups.list_groups(&ctx).await.unwrap().is_empty());
}

#[tokio::test]
async fn builtin_policy_assignment_refuses_root_and_unknown_users() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    for (user, expected) in [("unit-root", IamError::IAMActionNotAllowed), ("unknown-reader", IamError::NoSuchUser)] {
        let request = admin_types::PolicyAssociationReq {
            user: user.into(), policies: vec!["readonly".into()], ..Default::default()
        };
        let error = iam.policy_db_update_builtin(&ctx, true, request).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &expected));
    }
}

#[tokio::test]
async fn group_removal_requires_the_iam_backend_and_a_builtin_group_directory() {
    let ctx = Ctx::background();
    let uninitialized = local_iam();
    let (rev, rejected) = uninitialized.remove_users_from_group(&ctx, "report-team", Vec::new()).await;
    assert!(rev.is_zero());
    assert!(s3lite_errkit::has(&rejected.unwrap_err(), &PeerError::ServerNotInitialized));

    let ldap = stored_iam_for(LDAP_USERS_SYS_TYPE).await;
    let (rev, rejected) = ldap.remove_users_from_group(&ctx, "report-team", Vec::new()).await;
    assert!(rev.is_zero());
    for error in [
        rejected.unwrap_err(),
        ldap.set_group_status(&ctx, "report-team", true).await.unwrap_err(),
        ldap.set_user_status(&ctx, "report-reader", admin_types::ACCOUNT_ENABLED).await.unwrap_err(),
    ] {
        assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
    }
}

#[tokio::test]
async fn named_policy_mappings_apply_to_the_user_and_matching_bucket_only() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let policies: &dyn PolicyAdministration = &iam;
    let assignments: &dyn PolicyAssignment = &iam;
    let queries: &dyn PolicyEntityQueries = &iam;
    let authorizer: &dyn RequestAuthorizer = &iam;
    add_reader(&iam, &ctx).await;
    assert!(!iam.is_allowed(get_report("report-reader", "reports")).await);
    policies.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    let request = admin_types::PolicyAssociationReq {
        user: "report-reader".into(),
        policies: vec!["read-reports".into()],
        ..Default::default()
    };
    let (_, added, effective) = assignments.policy_db_update_builtin(&ctx, true, request.clone()).await.unwrap();
    assert_eq!(added, ["read-reports"]);
    assert_eq!(effective, ["read-reports"]);
    assert_eq!(assignments.policy_db_get("report-reader", &[]).await.unwrap(), ["read-reports"]);
    let combined = assignments.get_combined_policy(&effective).await.unwrap();
    assert_eq!(combined, report_policy());
    assert!(authorizer.does_policy_allow("read-reports", get_report("report-reader", "reports")).await);
    assert!(!authorizer.does_policy_allow("read-reports", get_report("report-reader", "unrelated")).await);
    assert_eq!(queries.get_users_sys_type(), SRV_USERS_SYS_TYPE.get());
    assert!(iam.is_allowed(get_report("report-reader", "reports")).await);
    assert!(!iam.is_allowed(get_report("report-reader", "unrelated")).await);
    assert_eq!(policies.current_policies("unknown,read-reports").await.unwrap(), "read-reports");
    assert_eq!(queries.list_bucket_users(&ctx, "reports").await.unwrap().len(), 1);
    let (_, removed, effective) = assignments.policy_db_update_builtin(&ctx, false, request).await.unwrap();
    assert_eq!(removed, ["read-reports"]);
    assert!(effective.is_empty());
    assert!(!iam.is_allowed(get_report("report-reader", "reports")).await);
}

#[tokio::test]
async fn policy_inspection_and_deletion_preserve_the_builtin_defaults() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let policies: &dyn PolicyAdministration = &iam;
    let records: &dyn IamRecordSnapshots = &iam;
    let error = policies.delete_policy(&ctx, "readonly", true).await.unwrap_err();
    assert!(error.to_string().contains("inbuilt policy"));
    policies.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    let info = policies.info_policy("read-reports").unwrap();
    assert_eq!(policy::Policy::unmarshal_json(&info.policy).unwrap(), report_policy());
    assert!(policies.list_policies(&ctx, "reports").await.unwrap().contains_key("read-reports"));
    assert!(records.list_policy_docs(&ctx, "reports").await.unwrap().contains_key("read-reports"));
    policies.delete_policy(&ctx, "read-reports", true).await.unwrap();
    assert!(s3lite_errkit::has(&policies.info_policy("read-reports").unwrap_err(), &IamError::NoSuchPolicy));
    assert!(policies.info_policy("readonly").is_ok());
}

#[tokio::test]
async fn service_account_reads_return_the_policy_without_the_secret_or_session_token() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let admin: &dyn ServiceAccountAdministration = &iam;
    let lookup: &dyn CredentialLookup = &iam;
    let records: &dyn IamRecordSnapshots = &iam;
    let options = NewServiceAccountOpts {
        access_key: "report-service".to_owned(),
        secret_key: "unit-report-service-key".to_owned(),
        session_policy: Some(report_policy()),
        ..Default::default()
    };
    let (created, _) = admin.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    assert!(!created.session_token.is_empty());
    assert_eq!(lookup.is_service_account("report-service").unwrap(), (true, "report-reader".to_owned()));
    let (snapshot, snapshot_policy) = records.get_service_account_identity(&ctx, "report-service").await.unwrap();
    assert_eq!(snapshot.credentials.access_key, "report-service");
    assert_eq!(snapshot_policy, Some(report_policy()));
    let (projected, session) = admin.get_service_account(&ctx, "report-service").await.unwrap();
    assert_eq!(session, Some(report_policy()));
    assert!(projected.secret_key.is_empty() && projected.session_token.is_empty());
    let update = UpdateServiceAccountOpts { description: "reads report data".into(), ..Default::default() };
    admin.update_service_account(&ctx, "report-service", update).await.unwrap();
    let listed = admin.list_service_accounts(&ctx, "report-reader").await.unwrap();
    assert_eq!(listed[0].description, "reads report data");
    admin.delete_service_account(&ctx, "report-service", true).await.unwrap();
    assert!(admin.list_service_accounts(&ctx, "report-reader").await.unwrap().is_empty());
    let error = admin.get_service_account(&ctx, "report-service").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchServiceAccount));
}

fn report_session() -> auth::Credentials {
    let parent = "report-reader";
    let expires_at = Timestamp::now().unix() + 900;
    let mut claims = Map::from_iter([
        ("exp".to_owned(), json!(expires_at)),
        (PARENT_CLAIM.to_owned(), json!(parent)),
        (TOKEN_REVOKE_TYPE_CLAIM.to_owned(), json!("report-job")),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata(
        "report-session", "unit-report-sts-key", &mut claims, "unit-iam-signing-key",
    ).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials
}

#[tokio::test]
async fn temporary_credential_admin_methods_issue_project_and_revoke_one_session() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let admin: &dyn TemporaryCredentials = &iam;
    let lookup: &dyn CredentialLookup = &iam;
    let records: &dyn IamRecordSnapshots = &iam;
    let secrets: &dyn IamSecretKeys = &iam;
    add_reader(&iam, &ctx).await;
    admin.set_temp_user(&ctx, "report-session", report_session(), "").await.unwrap();
    assert_eq!(lookup.is_temp_user("report-session").unwrap(), (true, "report-reader".to_owned()));
    let (snapshot, snapshot_policy) = records.get_temp_account(&ctx, "report-session").await.unwrap();
    assert_eq!(snapshot.credentials.parent_user, "report-reader");
    assert!(snapshot_policy.is_none());
    assert_eq!(secrets.load_secret_key(&ctx, "report-session", STS_USER).await.unwrap(), "unit-report-sts-key");
    let (projected, session) = admin.get_temporary_account(&ctx, "report-session").await.unwrap();
    assert_eq!(projected.parent_user, "report-reader");
    assert!(projected.secret_key.is_empty() && projected.session_token.is_empty());
    assert!(session.is_none());
    assert_eq!(admin.list_sts_accounts(&ctx, "report-reader").await.unwrap().len(), 1);
    assert_eq!(admin.list_all_access_keys(&ctx).await.unwrap()[0].access_key, "report-session");
    admin.revoke_tokens(&ctx, "report-reader", "report-job").await.unwrap();
    assert!(admin.list_all_access_keys(&ctx).await.unwrap().is_empty());
    let error = admin.get_temporary_account(&ctx, "report-session").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchTempAccount));
    assert!(lookup.check_key(&ctx, "report-reader").await.unwrap().1);
    let (user, found) = lookup.get_user(&ctx, "report-reader").await;
    assert!(found);
    assert_eq!(user.credentials.access_key, "report-reader");
    assert!(!lookup.identity_record("report-session").unwrap().1);
}

#[tokio::test]
async fn a_policy_evaluation_before_initialization_denies_nonowners() {
    let iam = local_iam();
    let iam: &dyn RequestAuthorizer = &iam;
    let mut args = get_report("report-reader", "reports");
    assert!(!iam.is_allowed(args.clone()).await);
    args.is_owner = true;
    assert!(iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_whose_embedded_policy_cannot_be_parsed_is_never_read_as_an_unrestricted_one() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let options = NewServiceAccountOpts {
        access_key: "damaged-service".to_owned(),
        secret_key: "unit-damaged-service-key".to_owned(),
        preserve_empty_embedded_policy: true,
        claims: Map::from_iter([(policy::SESSION_POLICY_NAME.to_owned(), json!("bm90IGEgcG9saWN5"))]),
        ..Default::default()
    };
    let admin: &dyn ServiceAccountAdministration = &iam;
    admin.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    assert_eq!(iam.is_service_account("damaged-service").unwrap(), (true, "report-reader".to_owned()));

    let error = iam.get_service_account_identity(&ctx, "damaged-service").await.err().unwrap();
    let unreadable = policy::parse_config(&mut std::io::Cursor::new(b"not a policy".to_vec())).unwrap_err();
    assert_eq!(error.root_cause().to_string(), unreadable.root_cause().to_string(), "the stored token is read, then its policy is refused: {error:#}");
    assert!(iam.get_service_account(&ctx, "damaged-service").await.is_err(), "the projected read fails the same way");
}
