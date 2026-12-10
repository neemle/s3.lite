use super::*;

#[tokio::test]
async fn a_tag_condition_can_contribute_a_potential_grant_for_the_correct_iam_action() {
    let (app, iam) = named_reader_with_tag_policy().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    let (identity, valid) = iam.check_key(&ctx, "reports-auditor").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let read = policy::GET_OBJECT_ACTION;
    let tag = policy::GET_OBJECT_TAGGING_ACTION;
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, read, target).await);
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, tag, target).await);
    assert_eq!(request_info(&ctx).bucket_name.get(), "reports");
}

#[tokio::test]
async fn a_user_without_policy_assignments_has_no_potential_grant_to_read_an_object() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, head) = anonymous_report_request();
    let reader = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-unassigned-reader-key".into(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, "report-reader", reader).await.unwrap();
    let (identity, valid) = iam.check_key(&ctx, "report-reader").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, target).await);
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
}

#[tokio::test]
async fn a_signed_replication_read_returns_tags_only_while_its_replication_policy_allows() {
    use s3lite_s3client::signer::{EMPTY_SHA256, SignParams, SignRequest, sign_v4};
    use s3lite_time::Timestamp;

    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, _) = anonymous_report_request();
    let access_key = "reports-replicator";
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-report-replication-key".into(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, access_key, request).await.unwrap();
    let definition = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ReplicateTags","Resource":"arn:aws:s3:::reports/*"
    }]}"#).unwrap();
    iam.set_policy(&ctx, "replicate-report-tags", definition).await.unwrap();
    let mapping = MappedPolicyKey { name: access_key, user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, mapping, "replicate-report-tags").await.unwrap();
    let (identity, valid) = iam.check_key(&ctx, access_key).await.unwrap();
    assert!(valid);
    let mut signed = SignRequest {
        method: "GET".into(), host: "reports.example".into(), path: "/reports/daily.csv".into(), ..Default::default()
    };
    let params = SignParams::new(access_key, &identity.credentials.secret_key, "", "us-east-1");
    sign_v4(&mut signed, &params, EMPTY_SHA256, Timestamp::now());
    let mut headers = HeaderMap::new();
    headers.insert(http::header::HOST, signed.host.parse().unwrap());
    for (name, value) in signed.headers {
        headers.insert(http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    let head = ReqHead::new(&Method::GET, &signed.path.parse().unwrap(), &headers, "192.0.2.10:41000", true);
    request_info(&ctx).set_cred(identity.credentials);

    let tagging = (policy::GET_OBJECT_TAGGING_ACTION, "");
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, tagging, "team=audit").await, ERR_ACCESS_DENIED);
    assert!(can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
    iam.policy_db_set(&ctx, mapping, "").await.unwrap();
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
}

#[tokio::test]
async fn an_unloaded_identity_store_and_an_authorization_plugin_guess_no_object_tags() {
    let app = identity_backed_bucket_policy(REPORTS_ALLOW_ON_TAG);
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).cred.set(auth::create_credentials("report-reader", "unit-reader-key").unwrap());
    let action = policy::GET_OBJECT_ACTION;

    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty(),
        "an identity store that never loaded has no policy to read tag demands from");

    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        ..Default::default()
    }).unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));

    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty(),
        "the authorization plugin decides the request, so local policies are never searched for tags");
}

#[tokio::test]
async fn the_owner_of_an_object_is_never_told_that_a_policy_denies_the_action() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let tags = TagCtx { existing: "team=audit", request: None };
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await,
        "a caller that does not own the object is told about the deny");

    request_info(&ctx).set_owner(true);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await,
        "the owner of the object is never reported an explicit deny");
}

#[tokio::test]
async fn a_tag_candidate_that_leaves_the_rest_of_the_statement_unsatisfied_grants_nothing() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit","aws:username":"auditor"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    assert_eq!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await, ["team=audit"],
        "the tag test of the statement still names a candidate");

    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await, ERR_ACCESS_DENIED,
        "a candidate that fails the other test of the same statement never turns a storage error into access");
}

#[tokio::test]
async fn a_grant_that_is_not_stored_locally_is_assumed_to_exist() {
    let app = identity_backed_bucket_policy(REPORTS_DENY_READ);
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).cred.set(auth::create_credentials("report-reader", "unit-reader-key").unwrap());
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_ACTION;

    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "an identity store that never loaded cannot claim the caller holds no grant");

    let transport = reqwest::Client::builder().no_proxy()
        .dns_resolver(Arc::new(UnreachableAuthorizationEndpoint)).build().unwrap();
    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        transport: Some(transport),
        ..Default::default()
    }).unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));

    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "the authorization plugin holds the grants, so no local policy set is searched for them");
}
