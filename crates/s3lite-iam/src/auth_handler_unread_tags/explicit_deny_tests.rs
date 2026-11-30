use super::explicit_deny_check::ExplicitDenyCheck;
use crate::iam_sys::{iam_system, new_iam_handle};
use crate::internal::auth;
use crate::internal::config::policy::plugin;
use crate::internal::logger::{ReqInfo, set_req_info};
use crate::pkg::net::parse_httpurl;
use crate::pkg::policy;
use crate::{AppState, AuthCtx, AuthPorts, ReqHead, TagCtx};
use http::{HeaderMap, Method};
use reqwest::dns::{Name, Resolve, Resolving};
use s3lite_ctx::Ctx;
use std::future::{Ready, ready};
use std::sync::Arc;

struct UnreachablePolicyEndpoint;

impl Resolve for UnreachablePolicyEndpoint {
    fn resolve(&self, name: Name) -> Resolving {
        assert_eq!(name.as_str(), "authorization.invalid");
        Box::pin(ready(Err(std::io::Error::other("policy endpoint unavailable").into())))
    }
}

fn unstarted_deny_check() -> (Ctx, ReqHead, AuthCtx<'static>) {
    let app = Box::leak(Box::new(AppState::new()));
    let auth = AuthCtx::of(app);
    *app.iam.iam_sys.write() = Some(new_iam_handle(auth));
    let iam = iam_system(&app.iam);
    *iam.auth.active_cred().write() = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    let request = ReqHead::new(
        &Method::GET, &"/reports/daily.csv".parse().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true,
    );
    (set_req_info(&Ctx::background(), ReqInfo::default()), request, auth)
}

fn check_for<'a>(auth: &'a AuthCtx<'a>, request: &'a ReqHead, action: policy::Action, version_id: &str) -> ExplicitDenyCheck<'a, 'a> {
    ExplicitDenyCheck {
        auth,
        request_head: request,
        action,
        tags: TagCtx { existing: "visibility=private", request: None },
        bucket: "reports".to_owned(),
        object: "daily.csv".to_owned(),
        version_id: version_id.to_owned(),
        region: "eu-west-1".to_owned(),
    }
}

#[tokio::test]
async fn an_identity_store_that_never_loaded_cannot_be_asked_for_an_explicit_deny() {
    let (_ctx, request, auth) = unstarted_deny_check();
    let check = check_for(&auth, &request, policy::GET_OBJECT_ACTION, "");

    assert!(!check.denied_for_credentials(&auth::anonymous_credentials()).await);
}

#[tokio::test]
async fn a_versioned_action_asks_the_policy_about_the_requested_version_only() {
    let (_ctx, request, auth) = unstarted_deny_check();
    let retired = "550e8400-e29b-41d4-a716-446655440000";
    let check = check_for(&auth, &request, policy::GET_OBJECT_VERSION_ACTION, retired);

    let values = check.condition_values("eu-west-1", &auth::anonymous_credentials());

    assert_eq!(values.get("versionid"), Some(&vec![retired.to_owned()]));
    let plain = check_for(&auth, &request, policy::LIST_BUCKET_ACTION, "");
    assert!(plain.condition_values("eu-west-1", &auth::anonymous_credentials()).get("versionid").is_none(),
        "an action without a version component asks about no version at all");
}

#[tokio::test]
async fn a_configured_policy_endpoint_decides_the_explicit_deny_and_the_local_policies_are_not_consulted() {
    let (_ctx, request, auth) = unstarted_deny_check();
    let transport = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(Arc::new(UnreachablePolicyEndpoint))
        .build()
        .unwrap();
    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        transport: Some(transport),
        ..Default::default()
    })
    .unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));
    let check = check_for(&auth, &request, policy::GET_OBJECT_ACTION, "");

    assert!(check.denied_for_credentials(&auth::anonymous_credentials()).await, "an unreachable endpoint fails closed");
}
