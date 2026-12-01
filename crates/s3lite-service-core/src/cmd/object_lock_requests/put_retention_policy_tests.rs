use super::*;

#[tokio::test]
async fn governance_bypass_requires_an_authorized_identity_and_an_explicit_header() {
    let app = AppState::new();
    let now = Timestamp::now();
    let active = now + chrono::Duration::days(30);
    let reduced = now + chrono::Duration::days(10);
    let stored = objectlock::ObjectRetention {
        mode: (*objectlock::RET_GOVERNANCE).clone(),
        retain_until_date: objectlock::RetentionDate { time: Some(active) },
        ..Default::default()
    };
    let requested = objectlock::ObjectRetention {
        retain_until_date: objectlock::RetentionDate { time: Some(reduced) },
        ..stored.clone()
    };
    let credentials = auth::Credentials::default();
    let headers = ::http::HeaderMap::new();
    let uri = ::http::Uri::from_static("/records/report?retention");
    let head = ReqHead::new(&::http::Method::PUT, &uri, &headers, "192.0.2.10:9000", false);
    let mut request = PutRetentionRequest {
        iam: &app.iam,
        request_head: &head,
        retention: &requested,
        cred: &credentials,
        owner: false,
    };
    assert!(matches!(
        request.bypass_verdict(&stored, Some(now)),
        BypassVerdict::Locked
    ));
    assert!(matches!(request.bypass_verdict(&stored, None), BypassVerdict::Locked));

    let mut headers = headers;
    headers.insert(
        "x-amz-bypass-governance-retention",
        ::http::HeaderValue::from_static("true"),
    );
    let head = ReqHead::new(&::http::Method::PUT, &uri, &headers, "192.0.2.10:9000", false);
    request.request_head = &head;
    assert!(matches!(
        request.bypass_verdict(&stored, Some(now)),
        BypassVerdict::NeedsPermission
    ));
    assert!(
        !request
            .is_action_allowed(policy::BYPASS_GOVERNANCE_RETENTION_ACTION, "records", "report")
            .await
    );

    let held = ObjectInfo {
        bucket: "records".into(),
        name: "report".into(),
        user_defined: std::collections::HashMap::from([
            (objectlock::AMZ_OBJECT_LOCK_MODE.into(), "GOVERNANCE".into()),
            (
                objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.into(),
                active.to_rfc3339_nano(),
            ),
        ]),
        ..Default::default()
    };
    let error = request.enforce_bypass(&Ctx::background(), &held).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &AuthTokenError::Authentication));

    use crate::cmd::iam_directory_tests::TestDirectory;
    use std::sync::Arc;
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        allowed: Some(policy::BYPASS_GOVERNANCE_RETENTION_ACTION),
        ..Default::default()
    })));
    let authorized = auth::Credentials { access_key: "archive-retention-admin".into(), ..Default::default() };
    request.cred = &authorized;
    request.enforce_bypass(&Ctx::background(), &held).await.unwrap();
}

#[tokio::test]
async fn retention_authorization_uses_the_mode_and_date_the_caller_requests() {
    let app = AppState::new();
    let clock = || Ok(Timestamp::from_secs_nanos(1_790_000_000, 0));
    let until = clock().unwrap() + chrono::Duration::days(7);
    let retention = objectlock::ObjectRetention {
        mode: objectlock::RET_COMPLIANCE.clone(),
        retain_until_date: objectlock::RetentionDate { time: Some(until) },
        ..Default::default()
    };
    let cred = auth::Credentials {
        access_key: "archive-writer".into(),
        groups: vec!["archive".into()],
        ..Default::default()
    };
    let uri = ::http::Uri::from_static("/records/report?retention");
    let head = ReqHead::new(
        &::http::Method::PUT,
        &uri,
        &::http::HeaderMap::new(),
        "192.0.2.10:9000",
        false,
    );
    let request = PutRetentionRequest {
        iam: &app.iam,
        request_head: &head,
        retention: &retention,
        cred: &cred,
        owner: false,
    };
    let args = request
        .action_args(policy::PUT_OBJECT_RETENTION_ACTION, "records", "report", clock)
        .unwrap();
    assert_eq!(
        (
            args.account_name.as_str(),
            args.bucket_name.as_str(),
            args.object_name.as_str()
        ),
        ("archive-writer", "records", "report")
    );
    assert_eq!(args.groups, ["archive"]);
    assert_eq!(args.condition_values["object-lock-mode"], ["COMPLIANCE"]);
    assert_eq!(
        args.condition_values["object-lock-retain-until-date"],
        [until.to_rfc3339_opts(SecondsFormat::Secs, true)]
    );
    assert_eq!(args.condition_values["object-lock-remaining-retention-days"], ["7"]);

    let unavailable = || Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "retention clock timed out").into());
    assert!(
        request
            .action_args(policy::PUT_OBJECT_RETENTION_ACTION, "records", "report", unavailable)
            .is_none()
    );

    let unretained = ObjectInfo {
        bucket: "records".into(),
        name: "report".into(),
        ..Default::default()
    };
    assert!(request.enforce_bypass(&Ctx::background(), &unretained).await.is_ok());
}
