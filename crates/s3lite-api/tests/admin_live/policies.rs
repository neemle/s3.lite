//! The canned policies and their mappings to users and groups.
use crate::support::{Admin, Call, Reply};
use serde_json::{Value, json};

fn document() -> Value {
    let statement = json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::photos", "arn:aws:s3:::photos/*"]});
    json!({"Version": "2012-10-17", "Statement": [statement]})
}

async fn with_policy(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    admin
        .send(Call::admin("PUT", "/policies/viewer").json(&document()))
        .await
        .done();
    admin
}

async fn map(admin: &Admin, policy: &str, entity: &str, group: &str) -> Reply {
    let call = Call::admin("PUT", "/policy-mappings").query("policyName", policy);
    admin
        .send(call.query("userOrGroup", entity).query("isGroup", group))
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_created_policy_is_listed_and_read_in_both_versions() {
    let admin = with_policy("policies-read").await;
    let listed = admin.get("/policies").await.done().json();
    assert!(listed["viewer"].is_object(), "{listed}");
    let plain = admin.get("/policies/viewer").await.done().json();
    assert_eq!(plain["Version"], "2012-10-17", "{plain}");
    let dated = admin
        .send(Call::admin("GET", "/policies/viewer").query("v", "2"))
        .await
        .done()
        .json();
    assert!(dated.to_string().contains("viewer"), "{dated}");
    assert!(
        admin
            .send(Call::admin("GET", "/policies/viewer").query("v", "3"))
            .await
            .status
            >= 400
    );
    admin.get("/policies/missing").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_policies_of_a_bucket_name_it() {
    let admin = with_policy("policies-bucket").await;
    let listed = admin
        .send(Call::admin("GET", "/policies").query("bucket", "photos"))
        .await
        .done()
        .json();
    assert!(listed["viewer"].is_object(), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_and_names_that_make_no_policy_are_refused() {
    let admin = with_policy("policies-bad").await;
    for name in ["/policies/a,b", "/policies/%20spaced"] {
        let reply = admin.send(Call::admin("PUT", name).json(&document())).await;
        assert!(reply.status >= 400, "{name}: {}", reply.text());
    }
    for body in ["{not json", "{\"Statement\": []}", ""] {
        let reply = admin.send(Call::admin("PUT", "/policies/broken").body(body)).await;
        assert!(reply.status >= 400, "{body:?}: {}", reply.text());
    }
    let large = Call::admin("PUT", "/policies/large").body(vec![b' '; 30 << 10]);
    assert!(admin.send(large).await.status >= 400);
    assert!(admin.get("/policies/a,b").await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_mapped_to_a_user_is_listed_and_removable_once_unmapped() {
    let admin = with_policy("policies-map").await;
    map(&admin, "viewer", "alice", "false").await.done();
    let entities = admin
        .send(Call::admin("GET", "/policy-mappings").query("user", "alice"))
        .await
        .done()
        .json();
    assert!(entities.to_string().contains("viewer"), "{entities}");
    let by_policy = admin
        .send(Call::admin("GET", "/policy-mappings").query("policy", "viewer"))
        .await
        .done()
        .json();
    assert!(by_policy.to_string().contains("alice"), "{by_policy}");
    assert!(
        admin.send(Call::admin("DELETE", "/policies/viewer")).await.status >= 400,
        "in use"
    );
    let detach = json!({"policies": ["viewer"], "user": "alice"});
    admin
        .send(Call::admin("POST", "/policy-mappings/detach").json(&detach))
        .await
        .done();
    admin.send(Call::admin("DELETE", "/policies/viewer")).await.done();
    admin.get("/policies/viewer").await.refused(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn mappings_to_entities_that_can_not_have_one_are_refused() {
    let admin = with_policy("policies-entity").await;
    for (entity, group) in [("nobody", "false"), ("nogroup", "true"), ("rootaccesskey", "false")] {
        let reply = map(&admin, "viewer", entity, group).await;
        assert!(reply.status >= 400, "{entity}: {}", reply.text());
    }
    assert!(map(&admin, "missing", "alice", "false").await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_and_detach_refuse_what_they_can_not_apply() {
    let admin = with_policy("policies-attach").await;
    for body in [
        json!({"policies": [], "user": "alice"}),
        json!({"policies": ["viewer"]}),
        json!({"policies": [""], "user": "alice"}),
        json!({"policies": ["viewer"], "user": "alice", "group": "crew"}),
        json!({"policies": ["viewer"], "user": "nobody"}),
    ] {
        let reply = admin
            .send(Call::admin("POST", "/policy-mappings/attach").json(&body))
            .await;
        assert!(reply.status >= 400, "{body}: {}", reply.text());
    }
    let swap = json!({"policies": ["viewer"], "user": "alice"});
    assert!(
        admin
            .send(Call::admin("POST", "/policy-mappings/swap").json(&swap))
            .await
            .status
            >= 400
    );
}
