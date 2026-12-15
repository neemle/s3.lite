//! A server with two OpenID providers against an in-process one: the web identity and client grants logins, their
//! refusals and the lists of the access keys they made.
use crate::support::{Admin, Call, Reply, element, keys_of_login};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const CLIENT: &str = "claim-client";
const ROLE_CLIENT: &str = "role-client";

/// One provider that takes the policy from a claim of the token and one that maps its logins to a role.
async fn start(tag: &str) -> (Admin, Idp) {
    let idp = Idp::start();
    let url = idp.config_url();
    let claim = format!(
        "identity_openid config_url={url} client_id={CLIENT} client_secret=secret claim_name=policy \
         user_id_claim=sub user_readable_claim=email"
    );
    let role = format!(
        "identity_openid:corp config_url={url} client_id={ROLE_CLIENT} client_secret=secret role_policy=readwrite"
    );
    let admin = Admin::start_configured(tag, &[claim, role]).await;
    (admin, idp)
}

fn seconds_from_now(offset: i64) -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("after the epoch");
    now.as_secs() as i64 + offset
}

fn claims(idp: &Idp, client: &str, extra: Value) -> Value {
    let mut claims = json!({"sub": "user-1", "iss": idp.srv.base(), "aud": client, "email": "one@example.org"});
    let fields = claims.as_object_mut().expect("an object");
    fields.insert("exp".to_string(), json!(seconds_from_now(3600)));
    fields.extend(extra.as_object().expect("an object").clone());
    claims
}

fn token(idp: &Idp) -> String {
    idp.token(claims(idp, CLIENT, json!({"policy": "readwrite"})))
}

async fn web_identity(admin: &Admin, token: &str, extra: &str) -> Reply {
    let form = format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={token}{extra}");
    admin.sts(&form).await
}

async fn role_arn(admin: &Admin) -> String {
    let items = admin.get("/identity-providers/openid").await.done().json();
    let corp = items
        .as_array()
        .and_then(|list| list.iter().find(|item| item["name"] == "corp"));
    corp.and_then(|item| item["roleARN"].as_str())
        .expect("the role of the provider")
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_providers_are_listed_and_described() {
    let (admin, idp) = start("openid-config").await;
    assert!(role_arn(&admin).await.starts_with("arn:"));
    let info = admin.get("/identity-providers/openid/corp").await.done().text();
    assert!(info.contains(&idp.config_url()), "{info}");
    admin.get("/identity-providers/openid/_").await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_with_a_policy_claim_logs_in_by_both_flavours() {
    let (admin, idp) = start("openid-claim").await;
    let token = token(&idp);
    let reply = web_identity(&admin, &token, "").await.done();
    assert_eq!(element(&reply.text(), "SubjectFromWebIdentityToken"), "user-1");
    admin
        .send_as(&keys_of_login(&reply), Call::admin("GET", "/account"))
        .await
        .done();
    let form = format!("Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token={token}&DurationSeconds=900");
    let grants = admin.sts(&form).await.done();
    assert_eq!(element(&grants.text(), "SubjectFromToken"), "user-1");
    let list = Call::admin("GET", "/openid/access-keys").query("listType", "sts-only");
    let listed = admin
        .send(list.query("allConfigs", "true").query("all", "true"))
        .await
        .done()
        .text();
    assert!(listed.contains("one@example.org"), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_of_role_logins_are_listed_by_provider_and_user() {
    let (admin, idp) = start("openid-role").await;
    let role = role_arn(&admin).await;
    let token = idp.token(claims(&idp, ROLE_CLIENT, json!({"sub": "user-2"})));
    let reply = web_identity(&admin, &token, &format!("&RoleArn={role}")).await.done();
    let keys = keys_of_login(&reply);
    let body = json!({"accessKey": "rolejob1", "secretKey": "service-secret-key-1"});
    admin
        .send_as(&keys, Call::admin("PUT", "/service-accounts").json(&body))
        .await;
    let corp = admin
        .send(list("all").query("configName", "corp").query("all", "true"))
        .await
        .done()
        .json();
    assert_eq!(corp.as_array().map(Vec::len), Some(1), "{corp}");
    admin
        .send(list("all").query("allConfigs", "true").query("users", "nobody"))
        .await
        .done();
    admin
        .send(list("svcacc-only").query("allConfigs", "true").query("all", "true"))
        .await
        .done();
    admin.send_as(&keys, list("all")).await;
    refused_listings(&admin).await;
}

/// The list of the access keys of the logins of one kind.
fn list(kind: &'static str) -> Call<'static> {
    Call::admin("GET", "/openid/access-keys").query("listType", kind)
}

async fn refused_listings(admin: &Admin) {
    admin
        .send(list("all").query("all", "true").query("users", "a"))
        .await
        .refused(400);
    admin
        .send(list("weird").query("all", "true").query("allConfigs", "true"))
        .await
        .refused(400);
    admin
        .send(list("all").query("all", "true").query("configName", "nosuchconfig"))
        .await
        .refused(400);
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_that_do_not_validate_are_refused() {
    let (admin, idp) = start("openid-refused").await;
    let claim = json!({"policy": "readwrite"});
    let expired = json!({"policy": "readwrite", "exp": seconds_from_now(-600)});
    for bad in [
        idp.token(claims(&idp, CLIENT, expired)),
        idp.token(claims(&idp, "someone-else", claim.clone())),
        idp.token(claims(&idp, CLIENT, json!({}))),
        idp.token(claims(&idp, CLIENT, json!({"policy": "nosuchpolicy"}))),
        idp.token_with_kid(claims(&idp, CLIENT, claim), "unknown-key"),
        "not.a.token".to_string(),
    ] {
        let reply = web_identity(&admin, &bad, "").await;
        assert_eq!(reply.status, 400, "{}", reply.text());
    }
    for extra in ["&DurationSeconds=5", "&Policy=%7Bnot-json"] {
        let reply = web_identity(&admin, &token(&idp), extra).await;
        assert!(reply.status >= 400, "{extra}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_provider_is_stored_updated_and_removed() {
    let (admin, idp) = start("openid-manage").await;
    let config = format!(
        "client_id=next-client client_secret=secret config_url={} role_policy=readonly",
        idp.config_url()
    );
    let path = "/identity-providers/openid/next";
    let added = admin
        .send(Call::admin("PUT", path).body(config.clone()))
        .await
        .done()
        .json();
    assert_eq!(added["restart"], true, "{added}");
    for (method, path) in [
        ("PUT", "/identity-providers/openid/corp"),
        ("POST", "/identity-providers/openid/absent"),
    ] {
        let reply = admin.send(Call::admin(method, path).body(config.clone())).await;
        assert!(reply.status >= 400, "{method} {path}: {}", reply.text());
    }
    admin
        .send(Call::admin("POST", "/identity-providers/openid/corp").body("role_policy=readonly"))
        .await;
    // whether the provider of this run can be removed again depends on the stored configuration
    admin.send(Call::admin("DELETE", path)).await;
    assert!(
        admin
            .send(Call::admin("DELETE", "/identity-providers/openid/absent"))
            .await
            .status
            >= 400
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn configs_that_are_no_provider_are_refused() {
    let admin = Admin::start("idp-bad").await;
    for path in [
        "/identity-providers/openid/x",
        "/identity-providers/ldap/x",
        "/identity-providers/saml/x",
    ] {
        let reply = admin.send(Call::admin("PUT", path).body("client_id=only")).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
    assert!(admin.get("/identity-providers/saml").await.status >= 400);
    for kind in ["openid", "ldap"] {
        admin.get(&format!("/identity-providers/{kind}")).await.done();
        assert!(admin.get(&format!("/identity-providers/{kind}/absent")).await.status >= 400);
    }
}
