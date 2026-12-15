//! The users of the built-in IAM: create, inspect, disable, remove, and what a plain user may do to itself.
use crate::support::{Admin, Call, Keys};
use serde_json::json;

const NAME: &str = "alice";
const SECRET: &str = "alice-secret-key-1";

async fn with_user(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    let body = json!({"secretKey": SECRET, "status": "enabled"});
    admin.send(Call::admin("PUT", "/users/alice").json(&body)).await.done();
    admin
}

/// The user made with a policy of its own, so that the calls about itself are answered.
async fn with_plain_user(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.add_plain_user(NAME, SECRET).await;
    admin
}

#[tokio::test(flavor = "multi_thread")]
async fn a_created_user_is_listed_and_described() {
    let admin = with_user("users-listed").await;
    let listed = admin.get("/users").await.done().json();
    assert_eq!(listed[NAME]["status"], "enabled", "{listed}");
    let info = admin.get("/users/alice").await.done().json();
    assert_eq!(info["status"], "enabled", "{info}");
    admin.get("/users/nobody").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_users_of_a_bucket_are_those_whose_policy_reaches_it() {
    let admin = with_user("users-bucket").await;
    admin.server.make_bucket("photos").await;
    let attach = json!({"policies": ["readwrite"], "user": NAME});
    admin
        .send(Call::admin("POST", "/policy-mappings/attach").json(&attach))
        .await
        .done();
    let users = admin
        .send(Call::admin("GET", "/users").query("bucket", "photos"))
        .await
        .done()
        .json();
    assert!(users[NAME].is_object(), "{users}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_user_can_not_sign_until_enabled_again() {
    let admin = with_plain_user("users-status").await;
    let keys = Keys::new(NAME, SECRET);
    let status = |value: &'static str| Call::admin("PUT", "/users/alice/status").query("status", value);
    admin.send(status("disabled")).await.done();
    admin
        .send_as(&keys, Call::admin("GET", "/users/alice"))
        .await
        .refused(403);
    admin.send(status("enabled")).await.done();
    admin.send_as(&keys, Call::admin("GET", "/users/alice")).await.done();
    assert!(admin.send(status("sleeping")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_changes_its_own_secret_but_not_its_status() {
    let admin = with_plain_user("users-self").await;
    let keys = Keys::new(NAME, SECRET);
    let body = json!({"secretKey": "alice-secret-key-2", "status": "enabled"});
    admin
        .send_as(&keys, Call::admin("PUT", "/users/alice").json(&body))
        .await
        .done();
    admin
        .send_as(&keys, Call::admin("GET", "/users/alice"))
        .await
        .refused(403);
    let renewed = Keys::new(NAME, "alice-secret-key-2");
    admin.send_as(&renewed, Call::admin("GET", "/users/alice")).await.done();
    let status = Call::admin("PUT", "/users/alice/status").query("status", "disabled");
    assert!(admin.send_as(&renewed, status).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policy_administers_nothing() {
    let admin = with_user("users-denied").await;
    let keys = Keys::new(NAME, SECRET);
    for (method, path) in [
        ("GET", "/users"),
        ("DELETE", "/users/alice"),
        ("GET", "/groups"),
        ("GET", "/policies"),
    ] {
        admin.send_as(&keys, Call::admin(method, path)).await.refused(403);
    }
    let body = json!({"secretKey": "bobs-secret-key-1", "status": "enabled"});
    admin
        .send_as(&keys, Call::admin("PUT", "/users/bob").json(&body))
        .await
        .refused(403);
    admin
        .send_as(&keys, Call::admin("GET", "/users/bob"))
        .await
        .refused(403);
}

#[tokio::test(flavor = "multi_thread")]
async fn names_and_bodies_a_user_cannot_be_made_from_are_refused() {
    let admin = with_user("users-bad").await;
    let good = json!({"secretKey": "some-secret-key-1", "status": "enabled"});
    for path in ["/users/rootaccesskey", "/users/%20spaced"] {
        let reply = admin.send(Call::admin("PUT", path).json(&good)).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
    let broken = Call::admin("PUT", "/users/bob").body("{not json");
    assert!(admin.send(broken).await.status >= 400);
    assert!(admin.send(Call::admin("DELETE", "/users/rootaccesskey")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_user_is_gone() {
    let admin = with_user("users-remove").await;
    admin.send(Call::admin("DELETE", "/users/alice")).await.done();
    admin.get("/users/alice").await.refused(404);
    let listed = admin.get("/users").await.done().json();
    assert!(listed.get(NAME).is_none(), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_information_names_the_buckets_the_caller_reaches() {
    let admin = with_user("users-account").await;
    admin.server.make_bucket("photos").await;
    let owner = admin.get("/account").await.done().json();
    assert!(owner.to_string().contains("photos"), "{owner}");
    let keys = Keys::new(NAME, SECRET);
    let account = Call::admin("GET", "/account").query("prefix-usage", "true");
    let limited = admin.send_as(&keys, account).await.done().json();
    assert!(!limited.to_string().contains("photos"), "{limited}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_with_a_read_policy_sees_the_bucket_of_its_account() {
    let admin = with_user("users-reader").await;
    admin.server.make_bucket("photos").await;
    let attach = json!({"policies": ["readonly"], "user": NAME});
    admin
        .send(Call::admin("POST", "/policy-mappings/attach").json(&attach))
        .await
        .done();
    let account = admin
        .send_as(&Keys::new(NAME, SECRET), Call::admin("GET", "/account"))
        .await
        .done()
        .json();
    assert!(
        account.to_string().contains("photos"),
        "the account does not list the bucket its policy reads"
    );
}
