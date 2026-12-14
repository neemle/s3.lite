//! The groups of the built-in IAM: members, status, and the removal of an empty group.
use crate::support::{Admin, Call, Keys, Reply};
use serde_json::{Value, json};

async fn with_group(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    members(&admin, "crew", &["alice"], false).await.done();
    admin
}

async fn members(admin: &Admin, group: &str, names: &[&str], is_remove: bool) -> Reply {
    let body = json!({"group": group, "members": names, "isRemove": is_remove});
    admin
        .send(Call::admin("PUT", &format!("/groups/{group}/members")).json(&body))
        .await
}

async fn group(admin: &Admin) -> Value {
    admin.get("/groups/crew").await.done().json()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_lists_its_members() {
    let admin = with_group("groups-list").await;
    let names = admin.get("/groups").await.done().json();
    assert!(names.to_string().contains("crew"), "{names}");
    assert!(group(&admin).await.to_string().contains("alice"));
    admin.get("/groups/nobody").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_is_disabled_and_enabled() {
    let admin = with_group("groups-status").await;
    let status = |value: &'static str| Call::admin("PUT", "/groups/crew/status").query("status", value);
    admin.send(status("disabled")).await.done();
    assert!(group(&admin).await.to_string().contains("disabled"));
    admin.send(status("enabled")).await.done();
    assert!(group(&admin).await.to_string().contains("enabled"));
    assert!(admin.send(status("sleeping")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_is_removed_once_it_is_empty() {
    let admin = with_group("groups-remove").await;
    assert!(
        members(&admin, "crew", &[], true).await.status >= 400,
        "it has a member"
    );
    members(&admin, "crew", &["alice"], true).await.done();
    members(&admin, "crew", &[], true).await.done();
    admin.get("/groups/crew").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn members_a_group_can_not_have_are_refused() {
    let admin = with_group("groups-bad").await;
    assert!(members(&admin, "crew", &["rootaccesskey"], false).await.status >= 400);
    assert!(members(&admin, "crew", &["nobody"], false).await.status >= 400);
    let temporary = admin.assume_role(&Keys::new("alice", "alice-secret-key-1")).await;
    assert!(members(&admin, "crew", &[&temporary.access], false).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_attached_to_a_group_is_listed_and_detached() {
    let admin = with_group("groups-policy").await;
    let body = json!({"policies": ["readonly"], "group": "crew"});
    let attached = admin
        .send(Call::admin("POST", "/policy-mappings/attach").json(&body))
        .await
        .done()
        .json();
    assert!(attached.to_string().contains("readonly"), "{attached}");
    let query = Call::admin("GET", "/policy-mappings").query("group", "crew");
    let entities = admin.send(query).await.done().json();
    assert!(entities.to_string().contains("readonly"), "{entities}");
    let detached = admin
        .send(Call::admin("POST", "/policy-mappings/detach").json(&body))
        .await
        .done()
        .json();
    assert!(detached.to_string().contains("readonly"), "{detached}");
}
