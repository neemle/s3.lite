//! The identity and access admin API under `/api/v1` (account, users, groups, policies and their mappings, service accounts,
//! temporary accounts, access keys, tokens, IAM export and import, identity providers, LDAP and OpenID): every route answers
//! by method and query pattern, a server without object layer answers in the JSON error format, the handlers read plain JSON
//! bodies, and the helpers behind them (list kinds, replication items, zip, expiration, policy names).
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, ZipBuf};
use s3lite_api::cmd::{
    ALL_SVC_ACCTS_FILE, IAM_EXPORT_FILES, IdpKind, access_key_info, access_key_list_kinds,
    add_expiration_to_cond_values, add_service_account_resp, encode_json_line, group_change_item,
    handle_create_update_validation, idp_config_line, idp_config_type, is_attach_operation,
    ldap_list_kinds, mapped_policy_names, new_service_account_item, policy_association_resp,
    service_account_info, set_group_status_admin_action, set_user_status_admin_action,
    user_change_item,
};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup, ZipIn, cfg, iam};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::api_errors::{ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST, ERR_NONE};
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_api::internal::config::Config;
use s3lite_api::admin_types;
use s3lite_api::pkg::policy;
use s3lite_time::Timestamp;
use tower::ServiceExt;

const BASE: &str = "/api/v1";

/// Every route: method, path with the query its patterns need.
const ROUTES: &[(&str, &str)] = &[
    ("GET", "/account"),
    ("GET", "/users?bucket=photos"),
    ("GET", "/users"),
    ("GET", "/users/alice"),
    ("PUT", "/users/alice"),
    ("DELETE", "/users/alice"),
    ("PUT", "/users/alice/status?status=disabled"),
    ("GET", "/groups"),
    ("GET", "/groups/staff"),
    ("PUT", "/groups/staff/members"),
    ("PUT", "/groups/staff/status?status=enabled"),
    ("GET", "/policies?bucket=photos"),
    ("GET", "/policies"),
    ("GET", "/policies/readonly"),
    ("PUT", "/policies/readonly"),
    ("DELETE", "/policies/readonly"),
    ("PUT", "/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false"),
    ("GET", "/policy-mappings?user=alice"),
    ("POST", "/policy-mappings/attach"),
    ("PUT", "/service-accounts"),
    ("GET", "/service-accounts"),
    ("GET", "/service-accounts/svc1"),
    ("POST", "/service-accounts/svc1"),
    ("DELETE", "/service-accounts/svc1"),
    ("GET", "/temporary-accounts/sts1"),
    ("GET", "/access-keys?listType=all"),
    ("GET", "/access-keys/AKIA"),
    ("DELETE", "/tokens/ldap"),
    ("GET", "/iam/export"),
    ("PUT", "/iam/import"),
    ("GET", "/identity-providers/openid"),
    ("GET", "/identity-providers/openid/dex1"),
    ("PUT", "/identity-providers/openid/dex1"),
    ("POST", "/identity-providers/openid/dex1"),
    ("DELETE", "/identity-providers/openid/dex1"),
    ("PUT", "/ldap/service-accounts"),
    ("GET", "/ldap/access-keys?userDN=uid%3Dalice"),
    ("GET", "/ldap/access-keys?listType=all"),
    ("GET", "/ldap/policy-mappings"),
    ("POST", "/ldap/policy-mappings/attach"),
    ("GET", "/openid/access-keys?listType=all"),
];

/// The routes whose query patterns need a parameter that the request leaves out.
const NEEDS_QUERY: &[(&str, &str)] = &[
    ("PUT", "/users/alice/status"),
    ("PUT", "/groups/staff/status"),
    ("GET", "/access-keys"),
    ("GET", "/ldap/access-keys"),
    ("GET", "/openid/access-keys"),
];

/// Paths of the admin_types protocol that this API does not serve any more.
const OLD_PATHS: &[(&str, &str)] = &[
    ("GET", "/minio/admin/v3/list-users"),
    ("PUT", "/minio/admin/v3/add-user?accessKey=alice"),
    ("GET", "/minio/admin/v3/accountinfo"),
    ("PUT", "/minio/admin/v3/import-iam"),
    ("PUT", "/minio/admin/v3/import-iam-v2"),
    ("GET", "/minio/admin/v3/idp-config/openid"),
    ("GET", "/minio/admin/v3/idp/ldap/list-access-keys-bulk?listType=all"),
    ("POST", "/minio/admin/v3/revoke-tokens/ldap"),
];

async fn send(router: axum::Router, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

async fn status(method: &str, path: &str) -> u16 {
    send(admin_routes(fresh()), method, &format!("{BASE}{path}")).await.status().as_u16()
}

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_is_served() {
    for (method, path) in ROUTES {
        let status = status(method, path).await;
        assert!(status != 404 && status != 405, "{method} {path}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_get_405() {
    for (_, path) in ROUTES {
        assert_eq!(status("PATCH", path).await, 405, "PATCH {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_query_parameter_is_no_route() {
    for (method, path) in NEEDS_QUERY {
        assert_eq!(status(method, path).await, 404, "{method} {path}");
    }
}

/// A path that is served for other methods answers 405 for a request that none of its query patterns match.
#[tokio::test(flavor = "multi_thread")]
async fn the_set_policy_route_needs_all_of_its_queries() {
    for uri in ["", "?policyName=p&userOrGroup=u", "?policyName=p&userOrGroup=u&isGroup=maybe"] {
        assert_eq!(status("PUT", &format!("/policy-mappings{uri}")).await, 405, "{uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_madmin_paths_are_gone() {
    for (method, uri) in OLD_PATHS {
        let status = send(admin_routes(fresh()), method, uri).await.status().as_u16();
        assert_eq!(status, 404, "{method} {uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_object_layer_the_reply_is_the_json_error() {
    for state in [fresh(), fresh()] {
        for (method, path) in ROUTES {
            let response = send(admin_routes(state), method, &format!("{BASE}{path}")).await;
            assert_eq!(response.status().as_u16(), 503, "{method} {path}");
            assert_eq!(response.headers().get("content-type").and_then(|value| value.to_str().ok()), Some("application/json"), "{method} {path}");
            assert!(response.headers().contains_key("x-amz-request-id"), "{method} {path}: standard headers");
            let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|error| panic!("{method} {path}: {error}"));
            assert!(json["error"].as_str().is_some_and(|error_text| error_text.contains("Server not initialized")), "{method} {path}: {json}");
        }
    }
}

/// A call as the route table would hand it to a handler.
fn call(method: &str, uri: &str, vars: &[(&str, &str)], body: &str) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).header("content-length", body.len()).body(Body::from(body.to_string())).unwrap();
    AdminCall::new(fresh(), "Test", RestReq::new(req), (s3lite_ctx::Ctx::background(), vars.iter().map(|(k, admin_call)| (k.to_string(), admin_call.to_string())).collect()))
}

/// The status and the JSON body of the error reply of a failed call.
async fn failure<T>(result: Result<T, AdminErr>) -> (u16, serde_json::Value) {
    let AdminErr(response) = result.err().expect("the call ends with an error reply");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).expect("a JSON error body"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_json_body_that_is_no_json_is_a_bad_request() {
    let mut admin_call = call("PUT", "/api/v1/groups/staff/members", &[("group", "staff")], "not json at all");
    let (status, body) = failure(admin_call.json_body::<admin_types::GroupAddRemove>(1 << 20).await).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_above_the_limit_is_too_large() {
    let mut admin_call = call("PUT", "/api/v1/users/alice", &[("accessKey", "alice")], &"x".repeat(100));
    let (status, body) = failure(admin_call.json_body::<admin_types::AddOrUpdateUserReq>(10).await).await;
    assert_eq!(status, 400);
    assert!(body["error"].as_str().is_some_and(|error_text| error_text.contains("exceeds the allowed maximum")), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_json_is_decoded() {
    let mut admin_call = call("PUT", "/api/v1/groups/staff/members", &[("group", "staff")], r#"{"members":["alice","bob"],"isRemove":true}"#);
    let request: admin_types::GroupAddRemove = admin_call.json_body(1 << 20).await.map_err(|_| "bad body").unwrap();
    assert_eq!(request.members, ["alice", "bob"]);
    assert!(request.is_remove);
    let mut admin_call = call("PUT", "/api/v1/users/alice", &[("accessKey", "alice")], r#"{"secretKey":"s3cr3tkey","status":"enabled"}"#);
    let user: admin_types::AddOrUpdateUserReq = admin_call.json_body(1 << 20).await.map_err(|_| "bad body").unwrap();
    assert_eq!(user.secret_key, "s3cr3tkey");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_query_value_wins_over_the_route_variable() {
    let admin_call = call("GET", "/api/v1/users?bucket=photos", &[("bucket", "other")], "");
    assert_eq!(admin_call.form("bucket"), "photos");
    assert_eq!(admin_call.form("accessKey"), "");
    let admin_call = call("GET", "/api/v1/users/alice", &[("accessKey", "alice")], "");
    assert_eq!(admin_call.form("accessKey"), "alice");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_known_identity_provider_types_are_served() {
    let (status, body) = failure(idp_config_type(&call("GET", "/api/v1/identity-providers/saml", &[("type", "saml")], ""))).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
    assert_eq!(idp_config_type(&call("GET", "/x", &[("type", "openid")], "")).ok().map(IdpKind::name), Some("openid"));
    assert_eq!(idp_config_type(&call("GET", "/x", &[("type", "ldap")], "")).ok().map(IdpKind::name), Some("ldap"));
}

#[tokio::test(flavor = "multi_thread")]
async fn policy_mapping_operations_are_attach_and_detach() {
    assert_eq!(is_attach_operation(&call("POST", "/x", &[("operation", "attach")], "")).ok(), Some(true));
    assert_eq!(is_attach_operation(&call("POST", "/x", &[("operation", "detach")], "")).ok(), Some(false));
    let (status, body) = failure(is_attach_operation(&call("POST", "/x", &[("operation", "bogus")], ""))).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
}

#[test]
fn policy_association_replies_name_what_was_attached_or_detached() {
    let at = utc_now();
    let attached = policy_association_resp(true, at, vec!["readonly".into()]);
    assert_eq!((attached.policies_attached.as_slice(), attached.policies_detached.len()), (&["readonly".to_string()][..], 0));
    let detached = policy_association_resp(false, at, vec!["readonly".into()]);
    assert_eq!((detached.policies_attached.len(), detached.policies_detached.as_slice()), (0, &["readonly".to_string()][..]));
    assert_eq!(detached.updated_at, at);
}

#[test]
fn identity_provider_types_have_their_sub_systems() {
    assert_eq!(IdpKind::OpenId.sub_sys(), "identity_openid");
    assert_eq!(IdpKind::Ldap.sub_sys(), "identity_ldap");
}

#[test]
fn identity_provider_config_is_a_key_value_line_of_its_target() {
    assert_eq!(idp_config_line("identity_openid", "_", b"client_id=a"), "identity_openid client_id=a");
    assert_eq!(idp_config_line("identity_openid", "dex1", b"client_id=a"), "identity_openid:dex1 client_id=a");
}

#[test]
fn create_and_update_of_a_named_identity_provider_need_the_right_state() {
    let (iam, cfg) = (&fresh().iam, Config::default());
    assert_eq!(handle_create_update_validation(iam, &cfg, IdpKind::OpenId, "dex1", true), ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST);
    assert_eq!(handle_create_update_validation(iam, &cfg, IdpKind::OpenId, "dex1", false), ERR_NONE);
}

#[test]
fn ldap_lists_of_one_user_default_to_both_kinds() {
    assert_eq!(ldap_list_kinds("sts-only"), (true, false));
    assert_eq!(ldap_list_kinds("svcacc-only"), (false, true));
    assert_eq!(ldap_list_kinds(""), (true, true));
    assert_eq!(ldap_list_kinds("bogus"), (true, true));
}

#[test]
fn group_status_picks_the_action() {
    assert_eq!(set_group_status_admin_action("disabled"), policy::DISABLE_GROUP_ADMIN_ACTION);
    assert_eq!(set_group_status_admin_action("enabled"), policy::ENABLE_GROUP_ADMIN_ACTION);
    assert_eq!(set_group_status_admin_action("anything"), policy::ENABLE_GROUP_ADMIN_ACTION, "only disabled is special");
}

#[test]
fn user_status_picks_the_action() {
    assert_eq!(set_user_status_admin_action("disabled"), policy::DISABLE_USER_ADMIN_ACTION);
    assert_eq!(set_user_status_admin_action("enabled"), policy::ENABLE_USER_ADMIN_ACTION);
    assert_eq!(set_user_status_admin_action(""), policy::ENABLE_USER_ADMIN_ACTION);
}

#[test]
fn list_types_pick_the_kinds_of_access_keys() {
    assert_eq!(access_key_list_kinds(admin_types::ACCESS_KEY_LIST_USERS_ONLY), Some((false, false)));
    assert_eq!(access_key_list_kinds(admin_types::ACCESS_KEY_LIST_STS_ONLY), Some((true, false)));
    assert_eq!(access_key_list_kinds(admin_types::ACCESS_KEY_LIST_SVCACC_ONLY), Some((false, true)));
    assert_eq!(access_key_list_kinds(admin_types::ACCESS_KEY_LIST_ALL), Some((true, true)));
    assert_eq!(access_key_list_kinds("bogus"), None);
    assert_eq!(access_key_list_kinds(""), None);
}

#[test]
fn replication_items_carry_what_changed() {
    let at = utc_now();
    let item = user_change_item("alice", None, true, at);
    assert_eq!(item.type_, admin_types::SRIAM_ITEM_IAM_USER);
    let user = item.iam_user.expect("user change");
    assert_eq!((user.access_key.as_str(), user.is_delete_req), ("alice", true));
    assert_eq!(item.updated_at, at);

    let request = admin_types::GroupAddRemove { group: "staff".into(), is_remove: true, ..Default::default() };
    let item = group_change_item(request, at);
    assert_eq!(item.type_, admin_types::SRIAM_ITEM_GROUP_INFO);
    let group = item.group_info.expect("group change");
    assert_eq!((group.update_req.group.as_str(), group.update_req.is_remove), ("staff", true));
}

#[test]
fn new_service_accounts_are_replicated_with_their_time() {
    let at = utc_now();
    let cred = s3lite_api::internal::auth::Credentials { access_key: "svc1".into(), parent_user: "alice".into(), ..Default::default() };
    let options = NewServiceAccountOpts::default();
    let item = new_service_account_item(&cred, &options, &admin_types::AddServiceAccountReq::default(), at);
    assert_eq!(item.type_, admin_types::SRIAM_ITEM_SVC_ACC);
    assert_eq!(item.updated_at, at);
    let create = item.svc_acc_change.and_then(|change| change.create).expect("a creation");
    assert_eq!((create.access_key.as_str(), create.parent.as_str()), ("svc1", "alice"));
    let response = add_service_account_resp(&cred);
    assert_eq!(response.credentials.access_key, "svc1");
}

#[test]
fn service_account_entries_show_the_account() {
    let svc = s3lite_api::internal::auth::Credentials { access_key: "svc1".into(), parent_user: "alice".into(), name: "backup".into(), ..Default::default() };
    let info = service_account_info(&svc);
    assert_eq!((info.access_key.as_str(), info.parent_user.as_str(), info.name.as_str()), ("svc1", "alice", "backup"));
    let key = access_key_info(&svc);
    assert_eq!((key.access_key.as_str(), key.name.as_str()), ("svc1", ""));
}

#[test]
fn json_line_ends_with_a_newline() {
    let line = encode_json_line(&serde_json::json!({"a": [1, 2]}));
    assert_eq!(line, b"{\"a\":[1,2]}\n");
}

#[test]
fn mapped_policy_names_split_at_commas() {
    assert_eq!(mapped_policy_names("readonly,writeonly"), ["readonly", "writeonly"]);
    assert_eq!(mapped_policy_names("one"), ["one"]);
}

#[test]
fn expiration_adds_the_remaining_seconds_to_the_condition_values() {
    let mut values = std::collections::HashMap::new();
    // no expiration, the zero time and the sentinel add nothing
    add_expiration_to_cond_values(&None, &mut values).unwrap();
    add_expiration_to_cond_values(&Some(Timestamp::zero()), &mut values).unwrap();
    assert!(values.is_empty());
    // a time in the past is refused
    let past = Timestamp::from_unix(Timestamp::now().unix() - 60, 0).unwrap();
    assert!(add_expiration_to_cond_values(&Some(past), &mut values).is_err());
    // a time in the future gives the seconds that are left
    let future = Timestamp::from_unix(Timestamp::now().unix() + 3600, 0).unwrap();
    add_expiration_to_cond_values(&Some(future), &mut values).unwrap();
    let secs: i64 = values["DurationSeconds"][0].parse().unwrap();
    assert!((3590..=3600).contains(&secs), "{secs}");
}

#[test]
fn iam_export_names_every_document() {
    assert_eq!(IAM_EXPORT_FILES.len(), 7);
    assert!(IAM_EXPORT_FILES.contains(&ALL_SVC_ACCTS_FILE));
    assert_eq!(format!("{IAM_ASSETS_DIR}/{ALL_POLICIES_FILE}"), "iam-assets/policies.json");
}

#[test]
fn zip_buffer_gives_an_archive_the_import_reads_back() {
    let mut zip = ZipBuf::new();
    for file in IAM_EXPORT_FILES.iter() {
        zip.add(&format!("{IAM_ASSETS_DIR}/{file}"), 0o600, Timestamp::now(), format!("{{\"file\":\"{file}\"}}").as_bytes()).unwrap();
    }
    let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
    assert_eq!(zin.names().len(), 7);
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zin.open("iam-assets/users.json").unwrap(), &mut text).unwrap();
    assert_eq!(text, "{\"file\":\"users.json\"}");
    // a file that is not in the archive is not found (the import skips it)
    assert!(zin.open("iam-assets/nothing.json").is_err());
}
