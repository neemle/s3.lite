//! The custom token login against an authentication plugin of the test, with and without a plugin that decides access.
use crate::support::{Admin, Call, Reply, element, keys_of_login, reply_of};
use s3lite_api::cmd::sts_routes;
use s3lite_testkit::http_server::{HttpServer, Resp};
use serde_json::json;

/// The plugin answers by the token it is given.
fn identity_plugin() -> HttpServer {
    HttpServer::start(|_, request| match request.query("token").as_deref() {
        Some("good") => Resp::json(
            200,
            &json!({"user": "carol", "maxValiditySeconds": 3600, "claims": {"dept": "a"}}),
        ),
        Some("no-user") => Resp::json(200, &json!({"user": "", "maxValiditySeconds": 3600, "claims": {}})),
        Some("denied") => Resp::json(403, &json!({"reason": "no entry for the token"})),
        _ => Resp::text(500, "broken"),
    })
}

async fn start(tag: &str, plugin: &HttpServer, more: Option<String>) -> (Admin, String) {
    let line = format!("identity_plugin url={}/authn role_policy=readwrite", plugin.base());
    let lines: Vec<String> = std::iter::once(line).chain(more).collect();
    let admin = Admin::start_configured(tag, &lines).await;
    let state = admin
        .app()
        .iam
        .authn_plugin()
        .expect("the identity plugin is configured");
    let arn = state.get_role_info().keys().next().expect("one role").string();
    (admin, arn)
}

/// The custom token login, whose parameters are in the query of the call.
async fn login(admin: &Admin, token: &str, arn: &str, duration: &str) -> Reply {
    let mut call = Call::admin("POST", "")
        .query("Action", "AssumeRoleWithCustomToken")
        .query("Version", "2011-06-15")
        .query("Token", token)
        .query("RoleArn", arn);
    if !duration.is_empty() {
        call = call.query("DurationSeconds", duration);
    }
    call.path = "/".to_string();
    reply_of(sts_routes(admin.app()).0, call.unsigned()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_the_plugin_knows_logs_in_and_others_are_refused() {
    let plugin = identity_plugin();
    let (admin, arn) = start("plugin-token", &plugin, None).await;
    let reply = login(&admin, "good", &arn, "1800").await.done();
    assert_eq!(element(&reply.text(), "AssumedUser"), "custom:carol");
    admin
        .send_as(&keys_of_login(&reply), Call::admin("GET", "/account"))
        .await
        .done();
    for (token, duration) in [
        ("denied", ""),
        ("no-user", ""),
        ("other", ""),
        ("", ""),
        ("good", "soon"),
    ] {
        let refused = login(&admin, token, &arn, duration).await;
        assert!(refused.status >= 400, "{token} {duration}: {}", refused.text());
    }
    for bad_arn in ["arn:s3lite:iam:::role/nobody", "role"] {
        let refused = login(&admin, "good", bad_arn, "").await;
        assert!(refused.status >= 400, "{bad_arn}: {}", refused.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_plugin_decides_what_a_login_may_do() {
    let plugin = identity_plugin();
    let decides = HttpServer::start(|_, _| Resp::json(200, &json!({"result": {"allow": true}})));
    let line = format!("policy_plugin url={}", decides.base());
    let (admin, arn) = start("plugin-policy", &plugin, Some(line)).await;
    let keys = keys_of_login(&login(&admin, "good", &arn, "").await.done());
    admin.send_as(&keys, Call::admin("GET", "/users")).await.done();
    admin.send_as(&keys, Call::admin("GET", "/info")).await.done();
    assert!(!decides.requests().is_empty(), "the plugin was asked");
}
