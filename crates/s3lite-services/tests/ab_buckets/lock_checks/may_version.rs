use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use crate::lock_checks::constants::{FUTURE, PAST, RETENTION, VERSION};
use crate::lock_checks::locked_retention::{head, locked_server, lookup, not_found, retention_info, stored_with};
use crate::lock_checks::case::Case;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retention_may_be_extended_but_shortened_only_for_governance_by_one_who_may_bypass_it() {
    let server = locked_server("olk-retention").await;
    let user = server.add_user("retainer", "retainersecret1234", Some(&serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:PutObjectRetention"], "Resource": ["arn:aws:s3:::docs/*"], "Condition": {"NumericLessThanEquals": {"s3:object-lock-remaining-retention-days": "30"}}},
        {"Effect": "Allow", "Action": ["s3:BypassGovernanceRetention"], "Resource": ["arn:aws:s3:::docs/allowed/*"]}]}).to_string())).await;
    let requested = |mode: &str, until: Option<&str>| objectlock::ObjectRetention {
        mode: objectlock::RetMode(mode.to_string()),
        retain_until_date: objectlock::RetentionDate { time: until.map(|text| Timestamp::parse_rfc3339(text).unwrap()) },
        ..Default::default()
    };
    let soon = (Timestamp::now() + std::time::Duration::from_secs(10 * 86_400 + 3_600)).to_rfc3339_secs();
    let far = (Timestamp::now() + std::time::Duration::from_secs(100 * 86_400)).to_rfc3339_secs();
    let request_head = head("/docs/obj", &[]);
    let bypass_head = head("/docs/allowed/obj", &[("x-amz-bypass-governance-retention", "true")]);
    let plain_bypass_head = head("/docs/obj", &[("x-amz-bypass-governance-retention", "true")]);
    let allowed = |retention: &objectlock::ObjectRetention, head: &ReqHead, cred: &auth::Credentials| {
        let (retention, head, cred) = (retention.clone(), head.clone(), cred.clone());
        let iam = &server.app.iam;
        async move { PutRetentionRequest { iam, request_head: &head, retention: &retention, cred: &cred, owner: false }.is_action_allowed(policy::PUT_OBJECT_RETENTION_ACTION, BUCKET, "obj").await }
    };

    // the conditions of the policy see the days that remain, rounded up; an anonymous caller is never allowed
    assert!(allowed(&requested("GOVERNANCE", Some(&soon)), &request_head, &user).await);
    assert!(!allowed(&requested("GOVERNANCE", Some(&far)), &request_head, &user).await);
    assert!(allowed(&requested("", None), &request_head, &user).await, "clearing the retention has no days left");
    assert!(allowed(&requested("GOVERNANCE", Some(PAST)), &request_head, &user).await, "a date in the past has none either");
    assert!(!allowed(&requested("GOVERNANCE", Some(&soon)), &request_head, &auth::Credentials::default()).await);
    let exact = (Timestamp::now() + std::time::Duration::from_secs(86_400 * 30)).to_rfc3339_secs();
    assert!(allowed(&requested("GOVERNANCE", Some(&exact)), &request_head, &user).await, "just under 30 days still rounds to 30");

    let enforce = |stored: ObjectInfo, retention: objectlock::ObjectRetention, head: ReqHead| {
        let iam = &server.app.iam;
        let user = user.clone();
        async move { PutRetentionRequest { iam, request_head: &head, retention: &retention, cred: &user, owner: false }.enforce_bypass(&Ctx::background(), &stored).await }
    };
    let stored = |mode: &str, until: &str| ObjectInfo { bucket: BUCKET.into(), name: "obj".into(), ..retention_info(mode, until) };
    enforce(ObjectInfo::default(), requested("GOVERNANCE", Some(FUTURE)), request_head.clone()).await.unwrap();
    enforce(stored("GOVERNANCE", PAST), requested("", None), request_head.clone()).await.unwrap();
    enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2999-06-01T00:00:00Z")), request_head.clone()).await.unwrap();
    enforce(stored("COMPLIANCE", FUTURE), requested("COMPLIANCE", Some("2999-06-01T00:00:00Z")), request_head.clone()).await.unwrap();
    let locked = |error: Error| s3lite_errkit::find::<_, ObjectLocked>(&error).is_some();
    assert!(locked(enforce(stored("COMPLIANCE", FUTURE), requested("COMPLIANCE", Some("2998-01-01T00:00:00Z")), request_head.clone()).await.failure()));
    assert!(locked(enforce(stored("COMPLIANCE", FUTURE), requested("GOVERNANCE", Some(FUTURE)), request_head.clone()).await.failure()));
    assert!(locked(enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2998-01-01T00:00:00Z")), request_head.clone()).await.failure()), "no bypass header");
    let denied = enforce(stored("GOVERNANCE", FUTURE), requested("GOVERNANCE", Some("2998-01-01T00:00:00Z")), plain_bypass_head).await.failure();
    assert!(s3lite_errkit::has(&denied, &AuthTokenError::Authentication), "the header alone is not enough");
    let mut allowed_object = stored("GOVERNANCE", FUTURE);
    allowed_object.name = "allowed/obj".into();
    let shortened = requested("GOVERNANCE", Some("2998-01-01T00:00:00Z"));
    let permitted = PutRetentionRequest { iam: &server.app.iam, request_head: &bypass_head, retention: &shortened, cred: &user, owner: false };
    permitted.enforce_bypass(&Ctx::background(), &allowed_object).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overwrite_is_refused_while_a_lock_protects_the_stored_version() {
    let server = locked_server("olk-overwrite-check").await;
    let sys = server.objects().sys_dirs().clone();
    let ctx = Ctx::background();
    let buckets = &server.app.buckets;

    // the system volume has no object lock, nor has a bucket that does not lock
    check_object_locked_for_overwrite(&*buckets.bucket_object_lock_sys, &ctx, (&sys, sys.meta(), "any"), &stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();
    let plain = TestServer::start("olk-overwrite-plain").await;
    plain.make_bucket(BUCKET).await;
    check_object_locked_for_overwrite(&*plain.app.buckets.bucket_object_lock_sys, &ctx, (&sys, BUCKET, "obj"), &stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();

    let overwrite = |stored: GetObjectInfoFn| {
        let (sys, ctx) = (sys.clone(), ctx.clone());
        let buckets = &server.app.buckets;
        async move { check_object_locked_for_overwrite(&*buckets.bucket_object_lock_sys, &ctx, (&sys, BUCKET, "obj"), &stored).await }
    };
    overwrite(not_found()).await.unwrap();
    overwrite(stored_with(&[])).await.unwrap();
    assert!(overwrite(stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.is_err());
    assert!(overwrite(stored_with(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)])).await.is_err());
    overwrite(stored_with(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", PAST)])).await.unwrap();
    assert!(overwrite(lookup(|| Err(anyhow!("disk gone")))).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_is_refused_for_overwrite_whatever_the_configuration_of_the_bucket_when_it_is_protected() {
    let server = locked_server("olk-version-check").await;
    let sys = server.objects().sys_dirs().clone();
    let ctx = Ctx::background();
    let check = |bucket: &'static str, version: &'static str, stored: GetObjectInfoFn| {
        let (sys, ctx) = (sys.clone(), ctx.clone());
        async move { check_version_locked_for_overwrite(&ctx, &sys, (bucket, "obj", version), &stored, TransitionOptions::default()).await }
    };
    let meta = Box::leak(sys.meta().to_string().into_boxed_str());
    check(meta, VERSION, stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.unwrap();
    check(BUCKET, VERSION, not_found()).await.unwrap();
    check(BUCKET, "", stored_with(&[])).await.unwrap();
    let error = check(BUCKET, VERSION, stored_with(&[("x-amz-object-lock-legal-hold", "ON")])).await.failure();
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some());
    assert!(check(BUCKET, "", stored_with(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)])).await.is_err());
    assert!(check(BUCKET, VERSION, lookup(|| Err(anyhow!("disk gone")))).await.is_err());
}

#[test]
fn a_delete_marker_may_not_replace_a_protected_version() {
    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "obj");
    let protected = retention_info("GOVERNANCE", FUTURE);
    let free = ObjectInfo::default();
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &free, None).unwrap();
    assert!(refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, None).is_err());
    let gone = s3lite_errkit::Shared::new(Error::new(ObjectNotFound::default()));
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, Some(&gone)).unwrap();
    let marker = s3lite_errkit::Shared::new(Error::new(MethodNotAllowed::default()));
    refuse_locked_marker_overwrite(&ctx, object, VERSION, &protected, Some(&marker)).unwrap();
    let broken = s3lite_errkit::Shared::new(anyhow!("disk gone"));
    assert!(refuse_locked_marker_overwrite(&ctx, object, VERSION, &free, Some(&broken)).failure().to_string().contains("disk gone"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_directory_object_with_a_version_of_its_own_is_looked_at_as_that_version_and_bad_headers_are_refused() {
    let server = locked_server("olk-dir-version").await;
    let mut directory = Case::new(&server, head(&format!("/docs/dir/?versionId={VERSION}"), &[]));
    directory.object = "dir/";
    directory.stored = stored_with(&[("x-amz-object-lock-legal-hold", "ON")]);
    assert_eq!(directory.run().await.err(), Some(ERR_OBJECT_LOCKED));

    let bad_hold = Case::new(&server, head("/docs/obj", &[("x-amz-object-lock-legal-hold", "MAYBE")]));
    assert!(bad_hold.run().await.is_err(), "a legal hold that is neither ON nor OFF");
    let mut bad_date = Case::new(&server, head("/docs/obj", &[RETENTION[0], ("x-amz-object-lock-retain-until-date", "tomorrow")]));
    bad_date.trusted = true;
    assert!(bad_date.run().await.is_err(), "a replica tolerates only retention headers that are missing, not wrong");
}
