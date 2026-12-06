use super::*;
use crate::cmd::{AppState, BucketPolicyQueries};
use crate::internal::logger::{ReqInfo, set_req_info};
use ::http::{HeaderMap, Method, Uri};
use s3lite_auth::auth;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const BUCKET: &str = "example-bucket";
const OBJECT: &str = "object.txt";
const VERSION: &str = "stored-version";

struct LocalPolicy {
    decisions: Mutex<VecDeque<(policy::Action, bool, bool)>>,
    version: Option<&'static str>,
}

impl LocalPolicy {
    fn expect(version: Option<&'static str>, decisions: impl Into<VecDeque<(policy::Action, bool, bool)>>) -> Arc<Self> {
        Arc::new(Self { decisions: Mutex::new(decisions.into()), version })
    }

    fn assert_all_checked(&self) {
        assert!(self.decisions.lock().unwrap().is_empty());
    }
}

s3lite_service_core::impl_hub_any!(LocalPolicy);

#[async_trait::async_trait]
impl BucketPolicyQueries for LocalPolicy {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Arc<policy::BucketPolicy>> {
        assert_eq!(bucket, BUCKET);
        let rules = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:PutObject","Resource":"arn:aws:s3:::example-bucket/object.txt"}]}"#;
        Ok(Arc::new(policy::parse_bucket_policy_config(&rules[..], bucket)?))
    }

    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        self.get_value(&args.bucket_name).await.unwrap().is_allowed(&args)
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for LocalPolicy {
    async fn is_allowed(&self, args: policy::Args) -> bool {
        let (action, deny_only, allowed) = self.decisions.lock().unwrap().pop_front().expect("expected IAM decision");
        assert_eq!(args.action, action);
        assert_eq!(args.deny_only, deny_only);
        assert_eq!(args.account_name, "ordinary-user");
        assert_eq!(args.groups, ["operators"]);
        assert_eq!(args.bucket_name, BUCKET);
        let expected_object = if matches!(action, policy::LIST_BUCKET_VERSIONS_ACTION | policy::LIST_BUCKET_ACTION) { "" } else { OBJECT };
        assert_eq!(args.object_name, expected_object);
        assert_eq!(args.claims["team"], "operations");
        assert!(!args.is_owner);
        if matches!(action, policy::DELETE_OBJECT_ACTION | policy::DELETE_OBJECT_VERSION_ACTION) {
            let actual = args.condition_values.get("versionid").map(|ids| ids.iter().map(String::as_str).collect::<Vec<_>>());
            assert_eq!(actual, self.version.map(|id| vec![id]));
        }
        allowed
    }

    async fn does_policy_allow(&self, _: &str, _: policy::Args) -> bool {
        unreachable!("named requests use the caller's policies")
    }

    async fn policy_sets_for_explicit_deny(&self, _: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        unreachable!("the caller passes deny_only to the IAM decision")
    }

    async fn unread_tag_policy_sets(&self, _: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        unreachable!("these requests do not fetch tag policies")
    }
}

fn credentials() -> auth::Credentials {
    auth::Credentials {
        access_key: "ordinary-user".to_owned(),
        groups: vec!["operators".to_owned()],
        claims: [("team".to_owned(), serde_json::json!("operations"))].into(),
        ..Default::default()
    }
}

fn request_context(version_id: &str) -> Ctx {
    set_req_info(&Ctx::background(), ReqInfo {
        bucket_name: BUCKET.to_owned().into(),
        object_name: OBJECT.to_owned().into(),
        version_id: version_id.to_owned().into(),
        cred: credentials().into(),
        ..Default::default()
    })
}

#[tokio::test]
async fn a_named_replication_delete_checks_the_effective_version_for_explicit_denial() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let ctx = request_context(VERSION);
    let uri = Uri::from_static("/example-bucket/object.txt");
    let request = ReqHead::new(&Method::DELETE, &uri, &HeaderMap::new(), "", false);

    for allowed in [true, false] {
        let iam = LocalPolicy::expect(Some(VERSION), [
            (policy::DELETE_OBJECT_ACTION, false, true),
            (policy::DELETE_OBJECT_VERSION_ACTION, true, allowed),
        ]);
        let code = authorize_replication_delete_using(&auth, &ctx, &request, &iam).await;
        assert_eq!(code, if allowed { ERR_NONE } else { ERR_ACCESS_DENIED });
        iam.assert_all_checked();
    }

    let denied = LocalPolicy::expect(Some(VERSION), [(policy::DELETE_OBJECT_ACTION, false, false)]);
    assert_eq!(authorize_replication_delete_using(&auth, &ctx, &request, &denied).await, ERR_ACCESS_DENIED);
    denied.assert_all_checked();

    let current = LocalPolicy::expect(None, [(policy::DELETE_OBJECT_ACTION, false, true)]);
    assert_eq!(authorize_replication_delete_using(&auth, &request_context(""), &request, &current).await, ERR_NONE);
    current.assert_all_checked();
}

#[tokio::test]
async fn a_named_put_uses_the_callers_permissions() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let uri = Uri::from_static("/example-bucket/object.txt");
    let request = ReqHead::new(&Method::PUT, &uri, &HeaderMap::new(), "", false);
    let cred = credentials();
    for allowed in [true, false] {
        let caller = PutCaller { bucket_name: BUCKET, object_name: OBJECT, request_tags: None, cred: &cred, owner: false };
        let iam = LocalPolicy::expect(None, [(policy::PUT_OBJECT_ACTION, false, allowed)]);
        let code = is_put_action_allowed_caller_using(&auth, &request, policy::PUT_OBJECT_ACTION, caller, &iam).await;
        assert_eq!(code, if allowed { ERR_NONE } else { ERR_ACCESS_DENIED });
        iam.assert_all_checked();
    }

    let no_explicit_retention = LocalPolicy::expect(None, []);
    let caller = PutCaller { bucket_name: BUCKET, object_name: OBJECT, request_tags: None, cred: &cred, owner: false };
    assert_eq!(is_put_action_allowed_caller_using(&auth, &request, policy::PUT_OBJECT_RETENTION_ACTION, caller, &no_explicit_retention).await, ERR_NONE);
    no_explicit_retention.assert_all_checked();

    for (name, value) in [
        (xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z"),
        (xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get(), "2024-01-01T00:00:00Z"),
    ] {
        let mut signed_fields = request.clone();
        signed_fields.headers.insert(name, value.parse().unwrap());
        let iam = LocalPolicy::expect(None, [(policy::PUT_OBJECT_RETENTION_ACTION, false, true)]);
        let caller = PutCaller { bucket_name: BUCKET, object_name: OBJECT, request_tags: None, cred: &cred, owner: false };
        assert_eq!(is_put_action_allowed_caller_using(&auth, &signed_fields, policy::PUT_OBJECT_RETENTION_ACTION, caller, &iam).await, ERR_NONE);
        iam.assert_all_checked();
    }

    let anonymous = auth::anonymous_credentials();
    let bucket_policy = LocalPolicy::expect(None, []);
    app.buckets.policy_sys.svc_set(Some(bucket_policy.clone()));
    let caller = PutCaller { bucket_name: BUCKET, object_name: OBJECT, request_tags: None, cred: &anonymous, owner: false };
    assert_eq!(is_put_action_allowed_caller_using(&auth, &request, policy::PUT_OBJECT_ACTION, caller, &bucket_policy).await, ERR_NONE);
    let mut evaluation = HeadAuthorization::from_request(&auth, &request_context(""), &request, policy::PUT_OBJECT_ACTION, TagCtx::default());
    evaluation.cred = anonymous;
    assert_eq!(evaluation.authorize_using(&bucket_policy).await, ERR_NONE);
    bucket_policy.assert_all_checked();
}

#[tokio::test]
async fn a_named_list_versions_request_can_fall_back_to_list_bucket() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let uri = Uri::from_static("/example-bucket?versions");
    let request = ReqHead::new(&Method::GET, &uri, &HeaderMap::new(), "", false);
    let ctx = request_context("");
    logger::request_info(&ctx).set_object_name(String::new());
    let evaluation = HeadAuthorization::from_request(&auth, &ctx, &request, policy::LIST_BUCKET_VERSIONS_ACTION, TagCtx::default());
    for (allowed, expected) in [(false, ERR_ACCESS_DENIED), (true, ERR_NONE)] {
        let iam = LocalPolicy::expect(None, [
            (policy::LIST_BUCKET_VERSIONS_ACTION, false, false),
            (policy::LIST_BUCKET_ACTION, false, allowed),
        ]);
        assert_eq!(evaluation.authorize_using(&iam).await, expected);
        iam.assert_all_checked();
    }
}
