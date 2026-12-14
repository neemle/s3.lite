//! Service accounts: created for oneself or for another user, edited, listed and removed.
use crate::support::{Admin, Call, Keys};
use serde_json::{Value, json};

const ALICE: &str = "alice";
const ALICE_SECRET: &str = "alice-secret-key-1";

async fn started(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.add_plain_user(ALICE, ALICE_SECRET).await;
    admin.server.add_user("bob", "bobs-secret-key-1", None).await;
    admin
}

fn alice() -> Keys {
    Keys::new(ALICE, ALICE_SECRET)
}

fn create(body: &Value) -> Call<'static> {
    Call::admin("PUT", "/service-accounts").json(body)
}

/// A service account of alice made by alice.
async fn own_account(admin: &Admin, access: &str) {
    let body = json!({"accessKey": access, "secretKey": "service-secret-key-1", "name": "job"});
    let made = admin.send_as(&alice(), create(&body)).await.done().json();
    assert_eq!(made["credentials"]["accessKey"], access, "{made}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_of_oneself_is_listed_described_and_signs() {
    let admin = started("svc-own").await;
    own_account(&admin, "alicejob1").await;
    let listed = admin
        .send_as(&alice(), Call::admin("GET", "/service-accounts"))
        .await
        .done()
        .json();
    assert_eq!(listed["accounts"][0]["accessKey"], "alicejob1", "{listed}");
    let info = admin
        .send_as(&alice(), Call::admin("GET", "/service-accounts/alicejob1"))
        .await
        .done()
        .json();
    assert_eq!(info["parentUser"], ALICE, "{info}");
    assert_eq!(info["impliedPolicy"], true, "{info}");
    let job = Keys::new("alicejob1", "service-secret-key-1");
    admin.send_as(&job, Call::admin("GET", "/account")).await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_access_key_information_names_the_kind_and_the_parent() {
    let admin = started("svc-info").await;
    own_account(&admin, "alicejob2").await;
    let info = admin.get("/access-keys/alicejob2").await.done().json();
    assert!(info.to_string().contains("Service Account"), "{info}");
    admin.get("/access-keys/nosuchkey").await.refused(404);
    assert!(
        admin.get("/access-keys/bob").await.status >= 400,
        "a user is no access key"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_changes_the_secret_the_status_and_the_policy() {
    let admin = started("svc-edit").await;
    own_account(&admin, "alicejob3").await;
    let statement = json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::photos/*"]});
    let policy = json!({"Version": "2012-10-17", "Statement": [statement]});
    let edit = json!({"newSecretKey": "service-secret-key-2", "newName": "renamed", "newPolicy": policy});
    admin
        .send(Call::admin("POST", "/service-accounts/alicejob3").json(&edit))
        .await
        .done();
    let info = admin.get("/service-accounts/alicejob3").await.done().json();
    assert_eq!(info["name"], "renamed", "{info}");
    assert_eq!(info["impliedPolicy"], false, "{info}");
    let off = Call::admin("POST", "/service-accounts/alicejob3").json(&json!({"newStatus": "off"}));
    admin.send(off).await.done();
    let job = Keys::new("alicejob3", "service-secret-key-2");
    admin.send_as(&job, Call::admin("GET", "/account")).await.refused(403);
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_that_can_not_be_applied_are_refused() {
    let admin = started("svc-edit-bad").await;
    own_account(&admin, "alicejob4").await;
    let update = |body: Value| Call::admin("POST", "/service-accounts/alicejob4").json(&body);
    for (keys, body) in [
        (Keys::root(), json!({"newStatus": "sleeping"})),
        (Keys::root(), json!({"newExpiration": "2001-01-01T00:00:00Z"})),
        (Keys::new("bob", "bobs-secret-key-1"), json!({"newName": "stolen"})),
    ] {
        let reply = admin.send_as(&keys, update(body.clone())).await;
        assert!(reply.status >= 400, "{body}: {}", reply.text());
    }
    let missing = Call::admin("POST", "/service-accounts/nosuchaccount").json(&json!({"newName": "other"}));
    assert!(admin.send(missing).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_made_for_another_user_only_by_who_may() {
    let admin = started("svc-other").await;
    let body = json!({"accessKey": "bobjob1", "secretKey": "service-secret-key-1", "targetUser": "bob"});
    admin.send_as(&alice(), create(&body)).await.refused(403);
    admin.send(create(&body)).await.done();
    let listed = admin
        .send(Call::admin("GET", "/service-accounts").query("user", "bob"))
        .await
        .done()
        .json();
    assert_eq!(listed["accounts"][0]["accessKey"], "bobjob1", "{listed}");
    let others = Call::admin("GET", "/service-accounts").query("user", "bob");
    admin.send_as(&alice(), others).await.refused(403);
    admin
        .send_as(&alice(), Call::admin("GET", "/service-accounts/bobjob1"))
        .await
        .refused(403);
    let nobody = json!({"accessKey": "nojob1", "secretKey": "service-secret-key-1", "targetUser": "nobody"});
    assert!(admin.send(create(&nobody)).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_that_make_no_account_are_refused() {
    let admin = started("svc-bad").await;
    for body in [
        json!({"accessKey": " spaced", "secretKey": "service-secret-key-1"}),
        json!({"accessKey": "rootaccesskey", "secretKey": "service-secret-key-1"}),
        json!({"accessKey": "pastjob", "secretKey": "service-secret-key-1", "expiration": "2001-01-01T00:00:00Z"}),
        json!({"accessKey": "badpolicy", "secretKey": "service-secret-key-1", "policy": {"Statement": 7}}),
        json!({"accessKey": "alice", "secretKey": "service-secret-key-1"}),
    ] {
        let reply = admin.send(create(&body)).await;
        assert!(reply.status >= 400, "{body}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_removed_by_its_user_and_hidden_from_others() {
    let admin = started("svc-remove").await;
    own_account(&admin, "alicejob5").await;
    let remove = || Call::admin("DELETE", "/service-accounts/alicejob5");
    admin
        .send_as(&Keys::new("bob", "bobs-secret-key-1"), remove())
        .await
        .refused(404);
    admin.send_as(&alice(), remove()).await.done();
    admin.send(remove()).await.refused(404);
    assert!(admin.send(Call::admin("DELETE", "/service-accounts/bob")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiring_account_with_a_session_policy_cannot_create_more() {
    let admin = started("svc-limited").await;
    let statement = json!({"Effect": "Allow", "Action": ["admin:CreateServiceAccount"]});
    let policy = json!({"Version": "2012-10-17", "Statement": [statement]});
    let expiration = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    let body = json!({"accessKey": "limited1", "secretKey": "service-secret-key-1", "policy": policy,
        "expiration": expiration});
    admin.send_as(&alice(), create(&body)).await.done();
    let limited = Keys::new("limited1", "service-secret-key-1");
    let more = json!({"accessKey": "limited2", "secretKey": "service-secret-key-1"});
    admin.send_as(&limited, create(&more)).await.refused(403);
}
