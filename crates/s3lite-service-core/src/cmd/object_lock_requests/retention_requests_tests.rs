use super::*;
use crate::cmd::{AppState, AuthCtx, MethodNotAllowed, ObjectInfo, ObjectLocked, ObjectNotFound, ReqHead};
use ::http::{HeaderMap, Method, Uri};
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::collections::HashMap;
use std::sync::Arc;

fn request(method: Method) -> ReqHead {
    ReqHead::new(
        &method,
        &"/records/audit.log?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d".parse::<Uri>().unwrap(),
        &HeaderMap::new(),
        "192.0.2.85:9000",
        false,
    )
}

fn retained_object(mode: &str, until: s3lite_time::Timestamp) -> ObjectInfo {
    ObjectInfo {
        bucket: "records".into(),
        name: "audit.log".into(),
        version_id: "a9d640a2-c379-470d-acec-6c3560c1c51d".into(),
        user_defined: HashMap::from([
            (objectlock::AMZ_OBJECT_LOCK_MODE.into(), mode.into()),
            (objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.into(), until.to_rfc3339_nano()),
        ]),
        ..Default::default()
    }
}

#[tokio::test]
async fn deletion_respects_active_retention_and_legal_holds() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let head = request(Method::DELETE);
    let object = ObjectToDelete {
        object_v: ObjectV { object_name: "audit.log".into(), ..Default::default() },
        ..Default::default()
    };
    let check = DeleteRetentionCheck { auth: &auth, ctx: &ctx, request_head: &head, bucket: "records", object: &object };
    let now = s3lite_time::Timestamp::now();

    for mode in ["COMPLIANCE", "GOVERNANCE"] {
        let active = retained_object(mode, now + chrono::Duration::days(1));
        let expired = retained_object(mode, now - chrono::Duration::days(1));
        assert!(check.enforce_bypass(&active, None).await.unwrap_err().downcast_ref::<ObjectLocked>().is_some());
        check.enforce_bypass(&expired, None).await.unwrap();
    }
    let mut held = retained_object("GOVERNANCE", now - chrono::Duration::days(1));
    held.user_defined.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    assert!(check.enforce_bypass(&held, None).await.unwrap_err().downcast_ref::<ObjectLocked>().is_some());
    check.enforce_bypass(&ObjectInfo::default(), None).await.unwrap();
}

#[tokio::test]
async fn deleting_an_already_absent_version_or_a_delete_marker_is_idempotent() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let head = request(Method::DELETE);
    let object = ObjectToDelete {
        object_v: ObjectV { object_name: "audit.log".into(), ..Default::default() },
        ..Default::default()
    };
    let check = DeleteRetentionCheck { auth: &auth, ctx: &ctx, request_head: &head, bucket: "records", object: &object };
    let marker = ObjectInfo { delete_marker: true, ..Default::default() };
    check.enforce_bypass(&marker, Some(MethodNotAllowed::default().into())).await.unwrap();
    let purge_in_progress = ObjectInfo {
        version_purge_status: s3lite_bucket_rules::internal::bucket::replication::VERSION_PURGE_PENDING.clone(),
        ..Default::default()
    };
    check.enforce_bypass(&purge_in_progress, Some(MethodNotAllowed::default().into())).await.unwrap();
    check.enforce_bypass(&ObjectInfo::default(), Some(ObjectNotFound::default().into())).await.unwrap();
    check.enforce_bypass(&ObjectInfo::default(), Some(crate::cmd::VersionNotFound::default().into())).await.unwrap();

    let unavailable = anyhow::anyhow!("metadata read failed");
    let error = check.enforce_bypass(&ObjectInfo::default(), Some(unavailable)).await.unwrap_err();
    assert_eq!(error.to_string(), "metadata read failed");
}

#[test]
fn expired_and_removed_object_retention_have_no_remaining_days() {
    use super::remaining_retention::remaining_retention_days;
    use s3lite_time::Timestamp;

    let now = Timestamp::from_secs_nanos(1_790_000_000, 0);
    assert_eq!(remaining_retention_days(Timestamp::default(), now), 0);
    assert_eq!(remaining_retention_days(now, now), 0);
    assert_eq!(remaining_retention_days(now - chrono::Duration::days(1), now), 0);
    assert_eq!(remaining_retention_days(now + chrono::Duration::seconds(1), now), 1);
}

struct BypassPermission(bool);
s3lite_host_ports::impl_hub_any!(BypassPermission);

#[async_trait::async_trait]
impl crate::cmd::RequestAuthorization for BypassPermission {
    async fn authorize_request(&self, _: &AuthCtx<'_>, ctx: &Ctx, _: &ReqHead, action: policy::Action) -> crate::cmd::APIErrorCode {
        assert_eq!(action, policy::BYPASS_GOVERNANCE_RETENTION_ACTION);
        let info = crate::internal::logger::request_info(ctx);
        assert_eq!(info.bucket_name.get(), "records");
        assert_eq!(info.object_name.get(), "audit.log");
        if self.0 { crate::cmd::ERR_NONE } else { crate::cmd::ERR_ACCESS_DENIED }
    }

    async fn metrics_request_authenticate(&self, _: &AuthCtx<'_>, _: &Ctx, _: &ReqHead) -> anyhow::Result<(Option<s3lite_auth::jwt::MapClaims>, Vec<String>, bool)> {
        unreachable!("deleting an object does not authenticate a metrics scrape")
    }
}

#[tokio::test]
async fn a_retained_governance_version_can_only_be_deleted_by_an_authorized_bypass_request() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let ctx = crate::internal::logger::set_req_info(&Ctx::background(), Arc::new(crate::internal::logger::ReqInfo::default()));
    let mut headers = HeaderMap::new();
    headers.insert("x-amz-bypass-governance-retention", ::http::HeaderValue::from_static("true"));
    let head = ReqHead::new(&Method::DELETE, &Uri::from_static("/records/audit.log"), &headers, "192.0.2.85:9000", false);
    let object = ObjectToDelete { object_v: ObjectV { object_name: "audit.log".into(), ..Default::default() }, ..Default::default() };
    let check = DeleteRetentionCheck { auth: &auth, ctx: &ctx, request_head: &head, bucket: "records", object: &object };
    let until = s3lite_time::Timestamp::now() + chrono::Duration::days(1);

    app.iam.request_auth.svc_set(Some(Arc::new(BypassPermission(false))));
    let error = check.enforce_bypass(&retained_object("GOVERNANCE", until), None).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_rpc_proto::cmd::AuthTokenError::Authentication));

    app.iam.request_auth.svc_set(Some(Arc::new(BypassPermission(true))));
    check.enforce_bypass(&retained_object("GOVERNANCE", until), None).await.unwrap();
    let error = check.enforce_bypass(&retained_object("COMPLIANCE", until), None).await.unwrap_err();
    assert!(error.downcast_ref::<ObjectLocked>().is_some());
}

#[tokio::test]
async fn compliance_retention_may_be_extended_but_cannot_be_shortened_or_removed() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let head = request(Method::PUT);
    let credentials = s3lite_auth::auth::Credentials::default();
    let now = s3lite_time::Timestamp::now();
    let stored = retained_object("COMPLIANCE", now + chrono::Duration::days(10));
    let extended = objectlock::ObjectRetention {
        mode: (*objectlock::RET_COMPLIANCE).clone(),
        retain_until_date: objectlock::RetentionDate { time: Some(now + chrono::Duration::days(20)) },
        ..Default::default()
    };
    let shortened = objectlock::ObjectRetention {
        retain_until_date: objectlock::RetentionDate { time: Some(now + chrono::Duration::days(5)) },
        ..extended.clone()
    };
    let removed = objectlock::ObjectRetention::default();
    let mut check = PutRetentionRequest {
        iam: &app.iam,
        request_head: &head,
        retention: &extended,
        cred: &credentials,
        owner: false,
    };

    check.enforce_bypass(&ctx, &stored).await.unwrap();
    for retention in [&shortened, &removed] {
        check.retention = retention;
        assert!(check.enforce_bypass(&ctx, &stored).await.unwrap_err().downcast_ref::<ObjectLocked>().is_some());
    }
    let expired = retained_object("COMPLIANCE", now - chrono::Duration::days(1));
    check.enforce_bypass(&ctx, &expired).await.unwrap();
    check.enforce_bypass(&ctx, &ObjectInfo::default()).await.unwrap();
}
