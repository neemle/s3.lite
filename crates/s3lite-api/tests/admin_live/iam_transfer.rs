//! The export of the IAM as a zip and its import: on the server it came from, on an empty one, and with bad documents.
use crate::support::{Admin, Call, Keys, Reply};
use s3lite_api::cmd::rest_kit::ZipBuf;
use s3lite_time::Timestamp;
use serde_json::{Value, json};

/// A server with a user, a group, their policy mappings and a service account.
async fn populated(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    let members = json!({"group": "crew", "members": ["alice"]});
    admin
        .send(Call::admin("PUT", "/groups/crew/members").json(&members))
        .await
        .done();
    for (entity, is_group) in [("alice", "false"), ("crew", "true")] {
        let map = Call::admin("PUT", "/policy-mappings").query("policyName", "readonly");
        admin
            .send(map.query("userOrGroup", entity).query("isGroup", is_group))
            .await
            .done();
    }
    let body = json!({"accessKey": "alicejob1", "secretKey": "service-secret-key-1", "targetUser": "alice"});
    admin
        .send(Call::admin("PUT", "/service-accounts").json(&body))
        .await
        .done();
    admin
}

async fn import(admin: &Admin, zip: Vec<u8>) -> Reply {
    admin.send(Call::admin("PUT", "/iam/import").body(zip)).await
}

/// A zip with one document under the directory of the IAM export.
fn zip_of(file: &str, data: &[u8]) -> Vec<u8> {
    let mut zip = ZipBuf::new();
    zip.add(&format!("iam-assets/{file}"), 0o600, Timestamp::now(), data)
        .expect("zip entry");
    zip.finish().expect("zip")
}

fn zip_json(file: &str, document: &Value) -> Vec<u8> {
    zip_of(file, &serde_json::to_vec(document).expect("JSON"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_imported_on_an_empty_server_brings_the_users_and_accounts() {
    let source = populated("iam-source").await;
    let zip = source.get("/iam/export").await.done().body;
    assert!(zip.starts_with(b"PK"));
    let target = Admin::start("iam-target").await;
    let result = import(&target, zip).await.done().json();
    assert!(result.to_string().contains("alicejob1"), "{result}");
    let listed = target.get("/users").await.done().json();
    assert_eq!(listed["alice"]["status"], "enabled", "{listed}");
    let job = Keys::new("alicejob1", "service-secret-key-1");
    target.send_as(&job, Call::admin("GET", "/account")).await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn importing_on_the_source_replaces_the_service_accounts() {
    let admin = populated("iam-twice").await;
    let zip = admin.get("/iam/export").await.done().body;
    let result = import(&admin, zip).await.done().json();
    assert!(result.to_string().contains("alicejob1"), "{result}");
    let listed = admin
        .send(Call::admin("GET", "/service-accounts").query("user", "alice"))
        .await
        .done()
        .json();
    assert_eq!(listed["accounts"].as_array().map(Vec::len), Some(1), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blank_policy_of_the_import_removes_the_policy() {
    let admin = Admin::start("iam-blank").await;
    let statement = json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::p/*"]});
    let document = json!({"Version": "2012-10-17", "Statement": [statement]});
    admin
        .send(Call::admin("PUT", "/policies/viewer").json(&document))
        .await
        .done();
    let blank = json!({"viewer": {"Version": "", "Statement": []}});
    let result = import(&admin, zip_json("policies.json", &blank)).await.done().json();
    assert!(result["removed"].to_string().contains("viewer"), "{result}");
    admin.get("/policies/viewer").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_that_can_not_be_read_end_the_import() {
    let admin = Admin::start("iam-unreadable").await;
    assert!(import(&admin, b"no zip at all".to_vec()).await.status >= 400);
    for file in [
        "policies.json",
        "users.json",
        "groups.json",
        "svcaccts.json",
        "user_mappings.json",
    ] {
        let reply = import(&admin, zip_of(file, b"{not json")).await;
        assert!(reply.status >= 400, "{file}: {}", reply.text());
    }
    let strange = json!({"odd": {"Version": "2012-10-17", "Statement": 7}});
    assert!(import(&admin, zip_json("policies.json", &strange)).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn entities_the_import_may_not_write_are_refused() {
    let admin = populated("iam-refused").await;
    let temporary = admin.assume_role(&Keys::new("alice", "alice-secret-key-1")).await;
    let user = json!({"secretKey": "some-secret-key-1", "status": "enabled"});
    let group = json!({"version": 1, "status": "enabled", "members": []});
    let mapping = json!({"version": 1, "policy": "readonly"});
    for (file, name, value) in [
        ("users.json", "rootaccesskey", &user),
        ("users.json", "alicejob1", &user),
        ("users.json", " spaced", &user),
        ("groups.json", " spaced", &group),
        ("user_mappings.json", temporary.access.as_str(), &mapping),
    ] {
        let reply = import(&admin, zip_json(file, &json!({name: value}))).await;
        assert!(reply.status >= 400, "{file} {name:?}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn entities_that_fail_are_reported_in_the_result() {
    let admin = populated("iam-failed").await;
    let users = json!({"carol": {"secretKey": "short", "status": "enabled"}});
    let result = import(&admin, zip_json("users.json", &users)).await.done().json();
    assert!(result["failed"].to_string().contains("carol"), "{result}");
    let groups = json!({"others": {"version": 1, "status": "disabled", "members": ["nobody"]}});
    let result = import(&admin, zip_json("groups.json", &groups)).await.done().json();
    assert!(result["failed"].to_string().contains("others"), "{result}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_group_status_of_the_import_is_applied() {
    let admin = populated("iam-group-status").await;
    let groups = json!({"crew": {"version": 1, "status": "disabled", "members": ["alice"]}});
    import(&admin, zip_json("groups.json", &groups)).await.done();
    let group = admin.get("/groups/crew").await.done().text();
    assert!(group.contains("disabled"), "{group}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_who_may_administer_the_iam_moves_it() {
    let admin = populated("iam-denied").await;
    let alice = Keys::new("alice", "alice-secret-key-1");
    admin
        .send_as(&alice, Call::admin("GET", "/iam/export"))
        .await
        .refused(403);
    admin
        .send_as(&alice, Call::admin("PUT", "/iam/import").body(Vec::new()))
        .await
        .refused(403);
}
