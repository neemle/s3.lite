use crate::tests::{Gateway, Req, gateway, run};
use http::StatusCode;
use crate::tests::objects::object_conditional::bucket;

#[test]
fn a_write_with_if_none_match_does_not_replace() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ifnone").await;
        let target = format!("{name}/obj");
        let first = Req::put(&target).header("If-None-Match", "*").body("one").send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let second = Req::put(&target).header("If-None-Match", "*").body("two").send(gw).await;
        assert_eq!(second.status, StatusCode::PRECONDITION_FAILED, "{}", second.shown());
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"one");
        let etag = Req::head(&target).send(gw).await.header("etag").to_string();
        let guarded = Req::put(&target).header("If-Match", &etag).body("three").send(gw).await;
        assert_eq!(guarded.status, StatusCode::OK, "{}", guarded.shown());
        let stale = Req::put(&target).header("If-Match", &etag).body("four").send(gw).await;
        assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED, "{}", stale.shown());
    });
}

#[test]
fn keys_with_special_characters_roundtrip() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "keys").await;
        for key in ["a b", "ünï/cødé", "plus+sign", "percent%20", "trailing/", "dot.dot", "eq=amp&q?"] {
            let put = Req::put(&format!("{name}/{key}")).body(key.as_bytes().to_vec()).send(gw).await;
            assert_eq!(put.status, StatusCode::OK, "{key}: {}", put.text());
            let got = Req::get(&format!("{name}/{key}")).send(gw).await;
            assert_eq!(got.body.as_ref(), key.as_bytes(), "{key}");
        }
        let traversal = Req::get(&format!("{name}/a/../b")).send(gw).await;
        assert_eq!(traversal.status, StatusCode::BAD_REQUEST);
    });
}

#[test]
fn another_user_without_a_policy_is_denied_and_anonymous_follows_the_bucket_policy() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "anon").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("secret").send(gw).await.status, StatusCode::OK);
        let denied = Req::get(&target).anonymous().send(gw).await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.shown());
        let policy = format!(
            r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{name}/*"]}}]}}"#
        );
        assert_eq!(Req::put(&name).query("policy", "").body(policy).send(gw).await.status, StatusCode::NO_CONTENT);
        let allowed = Req::get(&target).anonymous().send(gw).await;
        assert_eq!(allowed.body.as_ref(), b"secret", "{}", allowed.shown());
        let still_denied = Req::put(&target).anonymous().body("overwrite").send(gw).await;
        assert_eq!(still_denied.status, StatusCode::FORBIDDEN, "{}", still_denied.shown());
        let wrong_secret = Req::get(&target).user(super::super::gateway::ROOT_ACCESS, "wrong-secret-key").send(gw).await;
        assert_eq!(wrong_secret.error_code(), "SignatureDoesNotMatch", "{}", wrong_secret.shown());
        let unknown = Req::get(&target).user("nobody-at-all", "whatever-secret-key").send(gw).await;
        assert_eq!(unknown.error_code(), "InvalidAccessKeyId", "{}", unknown.shown());
    });
}
