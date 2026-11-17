//! The user, group, service account and access key admin APIs (native handlers): their routes answer by method and query
//! pattern, answer in the JSON error format while the server is not initialized, and the pure helpers behind them.
use axum::body::Body;
use s3lite_api::cmd::*;
use s3lite_api::madmin;
use s3lite_api::pkg::policy;
use tower::ServiceExt;

const BASE: &str = "/minio/admin/v3";

/// Every ported route: method, path with the query its patterns need.
const ROUTES: &[(&str, &str)] = &[
    ("DELETE", "/remove-user?accessKey=alice"),
    ("GET", "/list-users?bucket=photos"),
    ("GET", "/list-users"),
    ("GET", "/user-info?accessKey=alice"),
    ("PUT", "/update-group-members"),
    ("GET", "/group?group=staff"),
    ("GET", "/groups"),
    ("PUT", "/set-group-status?group=staff&status=enabled"),
    ("PUT", "/set-user-status?accessKey=alice&status=disabled"),
    ("PUT", "/add-user?accessKey=alice"),
    ("GET", "/temporary-account-info?accessKey=sts1"),
    ("PUT", "/add-service-account"),
    ("POST", "/update-service-account?accessKey=svc1"),
    ("GET", "/info-service-account?accessKey=svc1"),
    ("GET", "/list-service-accounts"),
    ("DELETE", "/delete-service-account?accessKey=svc1"),
    ("GET", "/list-access-keys-bulk?listType=all"),
];

/// The routes whose patterns need a query parameter that the request leaves out (path with the query it lacks).
const NEEDS_QUERY: &[(&str, &str)] = &[
    ("DELETE", "/remove-user"),
    ("GET", "/user-info"),
    ("GET", "/group"),
    ("PUT", "/set-group-status?group=staff"),
    ("PUT", "/set-group-status?status=enabled"),
    ("PUT", "/set-user-status?accessKey=alice"),
    ("PUT", "/set-user-status?status=enabled"),
    ("PUT", "/add-user"),
    ("GET", "/temporary-account-info"),
    ("POST", "/update-service-account"),
    ("GET", "/info-service-account"),
    ("DELETE", "/delete-service-account"),
    ("GET", "/list-access-keys-bulk"),
];

async fn send(router: axum::Router, method: &str, path: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(format!("{BASE}{path}")).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_ported_route_is_served() {
    for (method, path) in ROUTES {
        let status = send(adminRoutes(app(), true), method, path).await.status().as_u16();
        assert!(status != 404 && status != 405, "{method} {path}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_get_405() {
    for (_, path) in ROUTES {
        let status = send(adminRoutes(app(), true), "PATCH", path).await.status().as_u16();
        assert_eq!(status, 405, "PATCH {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_query_parameter_is_no_route() {
    for (method, path) in NEEDS_QUERY {
        let status = send(adminRoutes(app(), true), method, path).await.status().as_u16();
        assert_eq!(status, 404, "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_object_layer_the_reply_is_the_json_error() {
    for state in [app(), fresh()] {
        for (method, path) in ROUTES {
            let resp = send(adminRoutes(state, true), method, path).await;
            assert_eq!(resp.status().as_u16(), 503, "{method} {path}");
            assert_eq!(resp.headers().get("content-type").and_then(|v| v.to_str().ok()), Some("application/json"), "{method} {path}");
            assert!(resp.headers().contains_key("x-amz-request-id"), "{method} {path}: standard headers");
            let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
            let text = String::from_utf8_lossy(&body);
            assert!(text.contains("XMinioServerNotInitialized"), "{method} {path}: {text}");
        }
    }
}

#[test]
fn group_status_picks_the_action() {
    assert_eq!(setGroupStatusAdminAction("disabled"), policy::DisableGroupAdminAction);
    assert_eq!(setGroupStatusAdminAction("enabled"), policy::EnableGroupAdminAction);
    assert_eq!(setGroupStatusAdminAction("anything"), policy::EnableGroupAdminAction, "only disabled is special");
}

#[test]
fn user_status_picks_the_action() {
    assert_eq!(setUserStatusAdminAction("disabled"), policy::DisableUserAdminAction);
    assert_eq!(setUserStatusAdminAction("enabled"), policy::EnableUserAdminAction);
    assert_eq!(setUserStatusAdminAction(""), policy::EnableUserAdminAction);
}

#[test]
fn list_types_pick_the_kinds_of_access_keys() {
    assert_eq!(accessKeyListKinds(madmin::AccessKeyListUsersOnly), Some((false, false)));
    assert_eq!(accessKeyListKinds(madmin::AccessKeyListSTSOnly), Some((true, false)));
    assert_eq!(accessKeyListKinds(madmin::AccessKeyListSvcaccOnly), Some((false, true)));
    assert_eq!(accessKeyListKinds(madmin::AccessKeyListAll), Some((true, true)));
    assert_eq!(accessKeyListKinds("bogus"), None);
    assert_eq!(accessKeyListKinds(""), None);
}

#[test]
fn replication_items_carry_what_changed() {
    let at = UTCNow();
    let item = userChangeItem("alice", None, true, at);
    assert_eq!(item.Type, madmin::SRIAMItemIAMUser);
    let user = item.IAMUser.expect("user change");
    assert_eq!((user.AccessKey.as_str(), user.IsDeleteReq), ("alice", true));
    assert_eq!(item.UpdatedAt, at);

    let req = madmin::GroupAddRemove { Group: "staff".into(), IsRemove: true, ..Default::default() };
    let item = groupChangeItem(req, at);
    assert_eq!(item.Type, madmin::SRIAMItemGroupInfo);
    let group = item.GroupInfo.expect("group change");
    assert_eq!((group.UpdateReq.Group.as_str(), group.UpdateReq.IsRemove), ("staff", true));
}

#[test]
fn service_account_entries_show_the_account() {
    let svc = s3lite_api::internal::auth::Credentials { AccessKey: "svc1".into(), ParentUser: "alice".into(), Name: "backup".into(), ..Default::default() };
    let info = serviceAccountInfo(&svc);
    assert_eq!((info.AccessKey.as_str(), info.ParentUser.as_str(), info.Name.as_str()), ("svc1", "alice", "backup"));
}
