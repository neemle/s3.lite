//! The identity calls of the admin API one by one: what users, groups, temporary accounts and service accounts tell of
//! themselves, which requests are refused for their content, and what a change leaves behind.
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{READ_POLICY, Who, assume_role, send_as, service_account, start_with_users};
use s3lite_services::cmd::{PoolDecommissionControl, account, service};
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
use super::server::{Reply, TestServer};
use serde_json::json;

fn message(reply: &Reply) -> String {
    serde_json::from_slice::<serde_json::Value>(&reply.body).ok().and_then(|body| body["error"].as_str().map(str::to_string)).unwrap_or_default()
}

/// The reply of the call as the user, and the check of its status and a part of its message.
async fn expect(server: &TestServer, who: &Who, (method, path, body): (&str, &str, &str), (status, fragment): (u16, &str)) {
    let reply = send_as(server, who, method, path, body).await;
    assert_eq!(reply.status, status, "{method} {path} {body}: {}", reply.text());
    assert!(message(&reply).contains(fragment) || (fragment.is_empty() && status == 200), "{method} {path} {body}: {}", reply.text());
}

fn policy_of(info: &serde_json::Value) -> serde_json::Value {
    serde_json::from_str(info["policy"].as_str().unwrap_or("null")).unwrap_or_else(|error| panic!("no policy document ({error}) in {info}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn only_plain_users_are_removed_and_nobody_removes_themselves() {
    let server = start_with_users("details-remove").await;
    let (root, admin, alice) = (Who::root(), Who::user("admin1"), Who::user("alice"));
    let temp = assume_role(&server, &alice, None).await;
    let service = service_account(&server, &alice, json!({})).await;
    expect(&server, &root, ("DELETE", &format!("/api/v1/users/{}", temp.access_key), ""), (403, "not allowed")).await;
    expect(&server, &root, ("DELETE", &format!("/api/v1/users/{}", service.access_key), ""), (403, "not allowed")).await;
    expect(&server, &admin, ("DELETE", "/api/v1/users/admin1", ""), (403, "not allowed")).await;
    expect(&server, &admin, ("DELETE", "/api/v1/users/bob", ""), (200, "")).await;
    expect(&server, &root, ("GET", "/api/v1/users/bob", ""), (404, "")).await;
    let users = server.get("/api/v1/users").await.json();
    let mut names: Vec<&String> = users.as_object().unwrap().keys().collect();
    names.sort();
    assert_eq!(names, ["admin1", "alice"], "{users}");
}

#[tokio::test(flavor = "multi_thread")]
async fn members_join_an_existing_group_and_no_temporary_account_is_a_member() {
    let server = start_with_users("details-groups").await;
    let (root, alice) = (Who::root(), Who::user("alice"));
    let temp = assume_role(&server, &alice, None).await;
    expect(&server, &root, ("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"]}"#), (200, "")).await;
    expect(&server, &root, ("PUT", "/api/v1/groups/devs/members", r#"{"members":["bob"]}"#), (200, "")).await;
    let members = server.get("/api/v1/groups/devs").await.json()["members"].clone();
    assert_eq!(members, json!(["alice", "bob"]));
    let temp_member = json!({"members": [temp.access_key]}).to_string();
    expect(&server, &root, ("PUT", "/api/v1/groups/devs/members", &temp_member), (403, "not allowed")).await;
    expect(&server, &root, ("PUT", "/api/v1/groups/devs/status?status=disabled", ""), (200, "")).await;
    assert_eq!(server.get("/api/v1/groups/devs").await.json()["status"], "disabled");
    assert_eq!(server.get("/api/v1/groups").await.json(), json!(["devs"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_temporary_account_tells_its_session_policy_or_the_policies_of_its_user() {
    let server = start_with_users("details-temporary").await;
    let (alice, bob) = (Who::user("alice"), Who::user("bob"));
    let narrowed = assume_role(&server, &alice, Some(READ_POLICY)).await;
    let inherited = assume_role(&server, &alice, None).await;
    let without_policy = assume_role(&server, &bob, None).await;

    let session = server.get(&format!("/api/v1/temporary-accounts/{}", narrowed.access_key)).await.json();
    assert_eq!((session["parentUser"].as_str(), session["impliedPolicy"].as_bool()), (Some("alice"), Some(false)), "{session}");
    assert_eq!(policy_of(&session)["Statement"][0]["Action"], json!(["s3:GetObject"]), "{session}");
    let attached = server.get(&format!("/api/v1/temporary-accounts/{}", inherited.access_key)).await.json();
    assert_eq!(attached["impliedPolicy"], true, "{attached}");
    assert_eq!(policy_of(&attached)["Statement"][0]["Action"], json!(["s3:*"]), "the policy readwrite of alice: {attached}");
    let none = server.get(&format!("/api/v1/temporary-accounts/{}", without_policy.access_key)).await;
    assert_eq!(none.status, 200, "{}", none.text());
    assert_eq!(none.json()["parentUser"], "bob", "{}", none.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_tells_its_policy_its_expiration_and_what_it_was_given() {
    let server = start_with_users("details-service-info").await;
    let alice = Who::user("alice");
    let expiration = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let narrowed = service_account(&server, &alice, json!({"name": "reader", "description": "reads", "expiration": expiration, "policy": serde_json::from_str::<serde_json::Value>(READ_POLICY).unwrap()})).await;
    let inheriting = service_account(&server, &alice, json!({})).await;

    let info = send_as(&server, &alice, "GET", &format!("/api/v1/service-accounts/{}", narrowed.access_key), "").await.json();
    assert_eq!((info["name"].as_str(), info["description"].as_str(), info["impliedPolicy"].as_bool(), info["expiration"].as_str()), (Some("reader"), Some("reads"), Some(false), Some(expiration.as_str())), "{info}");
    assert_eq!(policy_of(&info)["Statement"][0]["Action"], json!(["s3:GetObject"]), "{info}");
    let implied = send_as(&server, &alice, "GET", &format!("/api/v1/service-accounts/{}", inheriting.access_key), "").await.json();
    assert_eq!((implied["impliedPolicy"].as_bool(), implied["expiration"].is_null()), (Some(true), true), "{implied}");
    assert_eq!(policy_of(&implied)["Statement"][0]["Action"], json!(["s3:*"]), "{implied}");

    let key = send_as(&server, &alice, "GET", &format!("/api/v1/access-keys/{}", narrowed.access_key), "").await.json();
    assert_eq!((key["userType"].as_str(), key["parentUser"].as_str(), key["expiration"].as_str()), (Some("STS"), Some("alice"), Some(expiration.as_str())), "an account that expires is an STS key as well: {key}");
    let key = send_as(&server, &alice, "GET", &format!("/api/v1/access-keys/{}", inheriting.access_key), "").await.json();
    assert_eq!((key["impliedPolicy"].as_bool(), key["expiration"].is_null()), (Some(true), true), "{key}");
    let sts = assume_role(&server, &alice, None).await;
    let key = send_as(&server, &alice, "GET", &format!("/api/v1/access-keys/{}", sts.access_key), "").await.json();
    assert_eq!(key["userType"], "STS", "{key}");

    let listed = send_as(&server, &alice, "GET", "/api/v1/service-accounts", "").await.json();
    assert_eq!(listed["accounts"].as_array().unwrap().len(), 2, "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_is_made_only_from_a_request_that_is_valid() {
    let server = start_with_users("details-service-create").await;
    let alice = Who::user("alice");
    let long_name = "n".repeat(33);
    let long_description = "d".repeat(257);
    let past = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let blank = r#"{"Version":"2012-10-17","Statement":[]}"#;
    for (what, body, status, fragment) in [
        ("a name that is too long", json!({"name": long_name}), 400, ""),
        ("a description that is too long", json!({"description": long_description}), 400, ""),
        ("a key with spaces", json!({"accessKey": " spaced ", "secretKey": "alice-key-secret-1"}), 400, ""),
        ("an expiration in the past", json!({"expiration": past}), 500, "unsupported expiration time"),
    ] {
        let reply = send_as(&server, &alice, "PUT", "/api/v1/service-accounts", &body.to_string()).await;
        assert_eq!(reply.status, status, "{what}: {}", reply.text());
        assert!(message(&reply).contains(fragment), "{what}: {}", reply.text());
    }
    // no expiration, a policy that says nothing and a policy that is null: the account has the policies of its user
    let bodies = [r#"{"expiration":"0001-01-01T00:00:00Z"}"#.to_string(), r#"{"policy":null}"#.to_string(), format!(r#"{{"policy":{blank}}}"#)];
    for body in &bodies {
        let created = send_as(&server, &alice, "PUT", "/api/v1/service-accounts", body).await;
        assert_eq!(created.status, 200, "{body}: {}", created.text());
        let key = created.json()["credentials"]["accessKey"].as_str().unwrap().to_string();
        let info = send_as(&server, &alice, "GET", &format!("/api/v1/service-accounts/{key}"), "").await.json();
        assert_eq!(info["impliedPolicy"], true, "{body}: {info}");
        let key_info = send_as(&server, &alice, "GET", &format!("/api/v1/access-keys/{key}"), "").await.json();
        assert!(key_info["expiration"].is_null(), "an account without an expiration has none to show: {body}: {key_info}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_changes_by_the_fields_of_the_request() {
    let server = start_with_users("details-service-update").await;
    let (root, alice) = (Who::root(), Who::user("alice"));
    let account = service_account(&server, &alice, json!({"name": "first"})).await;
    let path = format!("/api/v1/service-accounts/{}", account.access_key);
    let future = (chrono::Utc::now() + chrono::Duration::days(10)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let past = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let new_policy = json!({"newPolicy": serde_json::from_str::<serde_json::Value>(READ_POLICY).unwrap(), "newExpiration": future}).to_string();
    expect(&server, &root, ("POST", &path, &new_policy), (200, "")).await;
    let info = server.get(&path).await.json();
    assert_eq!((info["impliedPolicy"].as_bool(), info["expiration"].as_str(), info["name"].as_str()), (Some(false), Some(future.as_str()), Some("first")), "{info}");
    // a request without a policy, or with a null one, keeps the policy
    expect(&server, &root, ("POST", &path, r#"{"newPolicy":null,"newName":"second"}"#), (200, "")).await;
    let info = server.get(&path).await.json();
    assert_eq!((info["impliedPolicy"].as_bool(), info["name"].as_str()), (Some(false), Some("second")), "{info}");
    for (what, body, status) in [
        ("an expiration in the past", json!({"newExpiration": past}).to_string(), 500),
        ("a status that does not exist", r#"{"newStatus":"sleeping"}"#.to_string(), 400),
        ("a policy that is not JSON", r#"{"newPolicy":"{bad"}"#.to_string(), 400),
        ("a body that is not JSON", "not json".to_string(), 400),
    ] {
        let reply = send_as(&server, &root, "POST", &path, &body).await;
        assert_eq!(reply.status, status, "{what}: {}", reply.text());
    }
}
