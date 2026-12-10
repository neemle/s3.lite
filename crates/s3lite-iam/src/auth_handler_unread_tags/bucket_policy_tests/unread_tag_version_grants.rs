use super::*;

#[tokio::test]
async fn unread_object_tags_can_expose_a_retryable_storage_error_without_exposing_a_missing_key() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let candidates = policy_existing_object_tags_with(&auth, &ctx, &request, action).await;
    assert_eq!(candidates, ["team=audit"]);
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    let result = authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await;
    assert_eq!(result, ERR_NONE);
    let missing = ObjectNotFound { bucket: "reports".into(), object: "daily.csv".into(), ..Default::default() };
    let failure = anyhow::Error::new(missing);
    let result = authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await;
    assert_eq!(result, ERR_ACCESS_DENIED);
}

#[tokio::test]
async fn an_explicit_deny_on_version_tags_suppresses_the_object_tag_header() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObjectTagging","s3:GetObjectVersionTagging"],
         "Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersionTagging",
         "Resource":"arn:aws:s3:::reports/*","Condition":{"StringEquals":{"s3:ExistingObjectTag/visibility":"private"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    assert!(!can_return_object_tags_header(&auth, &ctx, &request, "archive-v1", "visibility=private").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &request, "archive-v1", "visibility=public").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &request, "", "visibility=private").await);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn a_missing_bucket_policy_supplies_no_anonymous_tag_candidates_or_deny() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/visibility":"private"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).set_bucket_name("other-reports".to_owned());
    let action = policy::GET_OBJECT_ACTION;
    let tags = TagCtx { existing: "visibility=private", request: None };
    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty());
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await);
}

#[tokio::test]
async fn a_versioned_request_falls_back_to_the_base_grant_until_an_explicit_deny_applies() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:versionid":"550e8400-e29b-41d4-a716-446655440000"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let retired = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440000");
    let active = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let denied = authorize_versioned_request_with_existing_tags(&auth, &ctx, &request, retired, "").await;
    let allowed = authorize_versioned_request_with_existing_tags(&auth, &ctx, &request, active, "").await;
    assert_eq!(denied, ERR_ACCESS_DENIED);
    assert_eq!(allowed, ERR_NONE);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn an_unread_tag_check_uses_the_version_grant_and_keeps_the_original_request_context() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let versioned = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    let potential = authorize_versioned_request_with_potential_tags(&auth, &ctx, &request, versioned).await;
    let unavailable = authorize_versioned_request_with_unread_tags(&auth, &ctx, &request, versioned, &failure).await;
    assert_eq!(potential, ERR_NONE);
    assert_eq!(unavailable, ERR_NONE);
    assert!(request_info(&ctx).version_id.get().is_empty());

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_VERSION_ACTION;
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await);
    let target = ObjRef { bucket: "other-reports", object: "unrelated.txt" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await);
    assert_eq!(request_info(&ctx).bucket_name.get(), "reports");
    assert_eq!(request_info(&ctx).object_name.get(), "daily.csv");
}

#[tokio::test]
async fn a_missing_version_keeps_a_tag_condition_unresolved() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit","s3:versionid":"550e8400-e29b-41d4-a716-446655440001"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let action = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let missing = anyhow::Error::new(VersionNotFound {
        bucket: "reports".into(), object: "daily.csv".into(), version_id: action.1.into(), ..Default::default()
    });
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, action, &missing).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, action).await, ERR_NONE);

    let no_version = (policy::GET_OBJECT_ACTION, "");
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, no_version).await, ERR_ACCESS_DENIED);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn a_plain_public_read_can_be_authorized_before_the_object_tags_are_available() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv"
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, action, &failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (action, ""), &failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, (action, "")).await, ERR_NONE);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, action, target).await);
}

#[tokio::test]
async fn a_base_tag_deny_hides_the_header_even_when_the_version_allows_tagging() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersionTagging","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectTagging","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"private"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let version = "550e8400-e29b-41d4-a716-446655440001";
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, version, "classification=private").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &head, version, "classification=public").await);
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "classification=public").await);
}

#[tokio::test]
async fn named_iam_users_get_tag_candidates_from_their_policy_and_explicit_denies_still_apply() {
    let (app, iam) = named_reader_with_tag_policy().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    let (identity, valid) = iam.check_key(&ctx, "reports-auditor").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);
    let action = policy::GET_OBJECT_ACTION;
    let candidates = policy_existing_object_tags_with(&auth, &ctx, &request, action).await;
    assert!(candidates.iter().any(|tags| tags.split('&').any(|tag| tag == "team=audit")));
    let private = TagCtx { existing: "team=audit&classification=private", request: None };
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &request, action, private).await);
    let public = TagCtx { existing: "team=audit&classification=public", request: None };
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, public).await);
}
