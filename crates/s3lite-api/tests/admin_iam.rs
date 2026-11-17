//! The identity and access admin API under `/api/v1` (account, users, groups, policies and their mappings, service accounts,
//! temporary accounts, access keys, tokens, IAM export and import, identity providers, LDAP and OpenID): every route answers
//! by method and query pattern, a server without object layer answers in the JSON error format, the handlers read plain JSON
//! bodies, and the helpers behind them (list kinds, replication items, zip, expiration, policy names).
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, ZipBuf};
use s3lite_api::cmd::*;
use s3lite_api::internal::config::Config;
use s3lite_api::madmin;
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

/// Paths of the madmin protocol that this API does not serve any more.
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
    send(adminRoutes(app(), true), method, &format!("{BASE}{path}")).await.status().as_u16()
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
        let status = send(adminRoutes(app(), true), method, uri).await.status().as_u16();
        assert_eq!(status, 404, "{method} {uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_object_layer_the_reply_is_the_json_error() {
    for state in [app(), fresh()] {
        for (method, path) in ROUTES {
            let resp = send(adminRoutes(state, true), method, &format!("{BASE}{path}")).await;
            assert_eq!(resp.status().as_u16(), 503, "{method} {path}");
            assert_eq!(resp.headers().get("content-type").and_then(|v| v.to_str().ok()), Some("application/json"), "{method} {path}");
            assert!(resp.headers().contains_key("x-amz-request-id"), "{method} {path}: standard headers");
            let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|err| panic!("{method} {path}: {err}"));
            assert!(json["error"].as_str().is_some_and(|e| e.contains("Server not initialized")), "{method} {path}: {json}");
        }
    }
}

/// A call as the route table would hand it to a handler.
fn call(method: &str, uri: &str, vars: &[(&str, &str)], body: &str) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).header("content-length", body.len()).body(Body::from(body.to_string())).unwrap();
    AdminCall {
        app: fresh(),
        api: "Test",
        r: RestReq::new(req),
        ctx: s3lite_ctx::Ctx::background(),
        vars: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

/// The status and the JSON body of the error reply of a failed call.
async fn failure<T>(r: Result<T, AdminErr>) -> (u16, serde_json::Value) {
    let AdminErr(resp) = r.err().expect("the call ends with an error reply");
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).expect("a JSON error body"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_json_body_that_is_no_json_is_a_bad_request() {
    let mut c = call("PUT", "/api/v1/groups/staff/members", &[("group", "staff")], "not json at all");
    let (status, body) = failure(c.json_body::<madmin::GroupAddRemove>(1 << 20).await).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_above_the_limit_is_too_large() {
    let mut c = call("PUT", "/api/v1/users/alice", &[("accessKey", "alice")], &"x".repeat(100));
    let (status, body) = failure(c.json_body::<madmin::AddOrUpdateUserReq>(10).await).await;
    assert_eq!(status, 400);
    assert!(body["error"].as_str().is_some_and(|e| e.contains("exceeds the allowed maximum")), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_json_is_decoded() {
    let mut c = call("PUT", "/api/v1/groups/staff/members", &[("group", "staff")], r#"{"members":["alice","bob"],"isRemove":true}"#);
    let req: madmin::GroupAddRemove = c.json_body(1 << 20).await.map_err(|_| "bad body").unwrap();
    assert_eq!(req.Members, ["alice", "bob"]);
    assert!(req.IsRemove);
    let mut c = call("PUT", "/api/v1/users/alice", &[("accessKey", "alice")], r#"{"secretKey":"s3cr3tkey","status":"enabled"}"#);
    let user: madmin::AddOrUpdateUserReq = c.json_body(1 << 20).await.map_err(|_| "bad body").unwrap();
    assert_eq!(user.SecretKey, "s3cr3tkey");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_query_value_wins_over_the_route_variable() {
    let c = call("GET", "/api/v1/users?bucket=photos", &[("bucket", "other")], "");
    assert_eq!(c.form("bucket"), "photos");
    assert_eq!(c.form("accessKey"), "");
    let c = call("GET", "/api/v1/users/alice", &[("accessKey", "alice")], "");
    assert_eq!(c.form("accessKey"), "alice");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_known_identity_provider_types_are_served() {
    let (status, body) = failure(idpConfigType(&call("GET", "/api/v1/identity-providers/saml", &[("type", "saml")], ""))).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
    assert_eq!(idpConfigType(&call("GET", "/x", &[("type", "openid")], "")).ok(), Some("openid".to_string()));
    assert_eq!(idpConfigType(&call("GET", "/x", &[("type", "ldap")], "")).ok(), Some("ldap".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn policy_mapping_operations_are_attach_and_detach() {
    assert_eq!(isAttachOperation(&call("POST", "/x", &[("operation", "attach")], "")).ok(), Some(true));
    assert_eq!(isAttachOperation(&call("POST", "/x", &[("operation", "detach")], "")).ok(), Some(false));
    let (status, body) = failure(isAttachOperation(&call("POST", "/x", &[("operation", "bogus")], ""))).await;
    assert_eq!(status, 400);
    assert!(body["error"].is_string(), "{body}");
}

#[test]
fn policy_association_replies_name_what_was_attached_or_detached() {
    let at = UTCNow();
    let attached = policyAssociationResp(true, at, vec!["readonly".into()]);
    assert_eq!((attached.PoliciesAttached.as_slice(), attached.PoliciesDetached.len()), (&["readonly".to_string()][..], 0));
    let detached = policyAssociationResp(false, at, vec!["readonly".into()]);
    assert_eq!((detached.PoliciesAttached.len(), detached.PoliciesDetached.as_slice()), (0, &["readonly".to_string()][..]));
    assert_eq!(detached.UpdatedAt, at);
}

#[test]
fn identity_provider_types_have_their_sub_systems() {
    assert_eq!(idpSubSys("openid"), "identity_openid");
    assert_eq!(idpSubSys("ldap"), "identity_ldap");
    assert_eq!(idpSubSys("saml"), "");
}

#[test]
fn identity_provider_config_is_a_key_value_line_of_its_target() {
    assert_eq!(idpConfigLine("identity_openid", "_", b"client_id=a"), "identity_openid client_id=a");
    assert_eq!(idpConfigLine("identity_openid", "dex1", b"client_id=a"), "identity_openid:dex1 client_id=a");
}

#[test]
fn create_and_update_of_a_named_identity_provider_need_the_right_state() {
    let (iam, cfg) = (&fresh().iam, Config::default());
    assert_eq!(handleCreateUpdateValidation(iam, &cfg, "identity_openid", "dex1", true), ErrAdminConfigIDPCfgNameDoesNotExist);
    assert_eq!(handleCreateUpdateValidation(iam, &cfg, "identity_openid", "dex1", false), ErrNone);
}

#[test]
fn ldap_lists_of_one_user_default_to_both_kinds() {
    assert_eq!(ldapListKinds("sts-only"), (true, false));
    assert_eq!(ldapListKinds("svcacc-only"), (false, true));
    assert_eq!(ldapListKinds(""), (true, true));
    assert_eq!(ldapListKinds("bogus"), (true, true));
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
fn new_service_accounts_are_replicated_with_their_time() {
    let at = UTCNow();
    let cred = s3lite_api::internal::auth::Credentials { AccessKey: "svc1".into(), ParentUser: "alice".into(), ..Default::default() };
    let opts = newServiceAccountOpts::default();
    let item = newServiceAccountItem(&cred, &opts, &madmin::AddServiceAccountReq::default(), at);
    assert_eq!(item.Type, madmin::SRIAMItemSvcAcc);
    assert_eq!(item.UpdatedAt, at);
    let create = item.SvcAccChange.and_then(|change| change.Create).expect("a creation");
    assert_eq!((create.AccessKey.as_str(), create.Parent.as_str()), ("svc1", "alice"));
    let resp = addServiceAccountResp(&cred);
    assert_eq!(resp.Credentials.AccessKey, "svc1");
}

#[test]
fn service_account_entries_show_the_account() {
    let svc = s3lite_api::internal::auth::Credentials { AccessKey: "svc1".into(), ParentUser: "alice".into(), Name: "backup".into(), ..Default::default() };
    let info = serviceAccountInfo(&svc);
    assert_eq!((info.AccessKey.as_str(), info.ParentUser.as_str(), info.Name.as_str()), ("svc1", "alice", "backup"));
    let key = accessKeyInfo(&svc);
    assert_eq!((key.AccessKey.as_str(), key.Name.as_str()), ("svc1", ""));
}

#[test]
fn json_line_ends_with_a_newline() {
    let line = jsonLine(&serde_json::json!({"a": [1, 2]})).unwrap();
    assert_eq!(line, b"{\"a\":[1,2]}\n");
}

#[test]
fn mapped_policy_names_split_at_commas() {
    assert_eq!(mappedPolicyNames("readonly,writeonly"), ["readonly", "writeonly"]);
    assert_eq!(mappedPolicyNames("one"), ["one"]);
}

#[test]
fn expiration_adds_the_remaining_seconds_to_the_condition_values() {
    let mut values = std::collections::HashMap::new();
    // no expiration, the zero time and the sentinel add nothing
    addExpirationToCondValues(&None, &mut values).unwrap();
    addExpirationToCondValues(&Some(Timestamp::zero()), &mut values).unwrap();
    assert!(values.is_empty());
    // a time in the past is refused
    let past = Timestamp::from_unix(Timestamp::now().unix() - 60, 0).unwrap();
    assert!(addExpirationToCondValues(&Some(past), &mut values).is_err());
    // a time in the future gives the seconds that are left
    let future = Timestamp::from_unix(Timestamp::now().unix() + 3600, 0).unwrap();
    addExpirationToCondValues(&Some(future), &mut values).unwrap();
    let secs: i64 = values["DurationSeconds"][0].parse().unwrap();
    assert!((3590..=3600).contains(&secs), "{secs}");
}

#[test]
fn iam_export_names_every_document() {
    assert_eq!(iamExportFiles.len(), 7);
    assert!(iamExportFiles.contains(&allSvcAcctsFile));
    assert_eq!(format!("{iamAssetsDir}/{allPoliciesFile}"), "iam-assets/policies.json");
}

#[test]
fn zip_buffer_gives_an_archive_the_import_reads_back() {
    let mut zip = ZipBuf::new();
    for file in iamExportFiles.iter() {
        zip.add(&format!("{iamAssetsDir}/{file}"), 0o600, Timestamp::now(), format!("{{\"file\":\"{file}\"}}").as_bytes()).unwrap();
    }
    let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
    assert_eq!(zin.names().len(), 7);
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zin.open("iam-assets/users.json").unwrap(), &mut text).unwrap();
    assert_eq!(text, "{\"file\":\"users.json\"}");
    // a file that is not in the archive is not found (the import skips it)
    assert!(zin.open("iam-assets/nothing.json").is_err());
}
