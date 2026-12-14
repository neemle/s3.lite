//! The access keys of the users in bulk, temporary accounts and the revocation of tokens.
use crate::support::{Admin, Call, Keys};
use serde_json::json;

fn alice() -> Keys {
    Keys::new("alice", "alice-secret-key-1")
}

/// A server where alice has a service account and temporary keys.
async fn started(tag: &str) -> (Admin, Keys) {
    let admin = Admin::start(tag).await;
    admin.add_plain_user("alice", "alice-secret-key-1").await;
    let body = json!({"accessKey": "alicejob1", "secretKey": "service-secret-key-1"});
    admin
        .send_as(&alice(), Call::admin("PUT", "/service-accounts").json(&body))
        .await
        .done();
    let temporary = admin.assume_role(&alice()).await;
    (admin, temporary)
}

fn keys_of(kind: &'static str) -> Call<'static> {
    Call::admin("GET", "/access-keys").query("listType", kind)
}

#[tokio::test(flavor = "multi_thread")]
async fn each_list_type_lists_its_kind_of_key() {
    let (admin, temporary) = started("keys-kinds").await;
    let every = admin.send(keys_of("all").query("all", "true")).await.done().text();
    assert!(
        every.contains("alicejob1") && every.contains(&temporary.access),
        "{every}"
    );
    let service = admin
        .send(keys_of("svcacc-only").query("users", "alice"))
        .await
        .done()
        .text();
    assert!(
        service.contains("alicejob1") && !service.contains(&temporary.access),
        "{service}"
    );
    let sts = admin
        .send(keys_of("sts-only").query("users", "alice"))
        .await
        .done()
        .text();
    assert!(sts.contains(&temporary.access) && !sts.contains("alicejob1"), "{sts}");
    let users = admin
        .send(keys_of("users-only").query("users", "alice"))
        .await
        .done()
        .json();
    assert!(users["alice"].is_object(), "{users}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_lists_its_own_keys_and_no_others() {
    let (admin, _) = started("keys-self").await;
    let own = admin.send_as(&alice(), keys_of("all")).await.done().text();
    assert!(own.contains("alicejob1"), "{own}");
    admin
        .send_as(&alice(), keys_of("all").query("users", "alice"))
        .await
        .done();
    admin
        .send_as(&alice(), keys_of("all").query("all", "true"))
        .await
        .refused(403);
    admin
        .send_as(&alice(), keys_of("all").query("users", "bob"))
        .await
        .refused(403);
    admin.send(keys_of("nothing")).await.refused(400);
    admin
        .send(keys_of("all").query("all", "true").query("users", "alice"))
        .await
        .refused(400);
}

#[tokio::test(flavor = "multi_thread")]
async fn kinds_a_user_has_no_key_of_leave_it_out() {
    let (admin, _) = started("keys-none").await;
    admin.server.add_user("bob", "bobs-secret-key-1", None).await;
    for kind in ["sts-only", "svcacc-only"] {
        let listed = admin.send(keys_of(kind).query("users", "bob")).await.done().json();
        assert!(listed.get("bob").is_none(), "{kind}: {listed}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_temporary_account_is_described_to_who_may_list_them() {
    let (admin, temporary) = started("keys-temporary").await;
    let path = format!("/temporary-accounts/{}", temporary.access);
    let info = admin.get(&path).await.done().json();
    assert_eq!(info["parentUser"], "alice", "{info}");
    admin.send_as(&alice(), Call::admin("GET", &path)).await.refused(403);
    assert!(admin.get("/temporary-accounts/nosuchkey").await.status >= 400);
    let key = admin
        .get(&format!("/access-keys/{}", temporary.access))
        .await
        .done()
        .text();
    assert!(key.contains("STS"), "{key}");
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_the_tokens_of_a_user_ends_its_temporary_keys() {
    let (admin, temporary) = started("keys-revoke").await;
    let own = || Call::admin("GET", "/account");
    admin.send_as(&temporary, own()).await.done();
    let revoke = Call::admin("DELETE", "/tokens/builtin")
        .query("user", "alice")
        .query("fullRevoke", "true");
    admin.send(revoke).await.done();
    admin.send_as(&temporary, own()).await.refused(403);
}

#[tokio::test(flavor = "multi_thread")]
async fn revocations_that_say_too_little_or_too_much_are_refused() {
    let (admin, temporary) = started("keys-revoke-bad").await;
    let revoke = || Call::admin("DELETE", "/tokens/builtin");
    admin.send(revoke().query("user", "alice")).await.refused(400);
    let both = revoke()
        .query("user", "alice")
        .query("fullRevoke", "true")
        .query("tokenRevokeType", "app");
    admin.send(both).await.refused(400);
    assert!(
        admin.send_as(&temporary, revoke()).await.status >= 400,
        "no type in the claims"
    );
    let of_root = revoke().query("user", "rootaccesskey").query("fullRevoke", "true");
    admin.send_as(&alice(), of_root).await.refused(403);
    admin
        .send_as(&temporary, revoke().query("tokenRevokeType", "app"))
        .await
        .done();
}
