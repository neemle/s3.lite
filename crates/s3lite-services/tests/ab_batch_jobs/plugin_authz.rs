//! A batch job under an authorization plugin: the plugin decides, the session policy of the submitter only narrows what it
//! allows, a plugin that cannot answer is an outage and not a refusal, and the corners of the submitter's identity that only a
//! damaged state shows.
use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const ALLOW: u8 = 0;
const DENY: u8 = 1;
const FAIL: u8 = 2;

fn plugin(mode: &Arc<AtomicU8>) -> HttpServer {
    let mode = mode.clone();
    HttpServer::start(move |_, _| match mode.load(Ordering::SeqCst) {
        ALLOW => Resp::json(200, &serde_json::json!({"result": true})),
        DENY => Resp::json(200, &serde_json::json!({"result": {"allow": false}})),
        _ => Resp::text(500, "the plugin is down"),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_plugin_decides_what_a_job_may_do_and_a_session_policy_only_narrows_it() {
    let mode = Arc::new(AtomicU8::new(ALLOW));
    let plugin = plugin(&mode);
    let server = TestServer::start_with_config("plugin-authz", &[format!("policy_plugin url={}", plugin.base())]).await;
    let user = job_user(&server, "alice").await;
    let submitter = submitter_of(&server, &user);
    let get = request(policy::GET_OBJECT_ACTION, "bucket", "key");

    Some(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&get)).await.unwrap();

    mode.store(DENY, Ordering::SeqCst);
    let denied = Some(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&get)).await.failure();
    assert!(is_batch_job_authz_error(&denied), "{denied}");

    mode.store(FAIL, Ordering::SeqCst);
    let outage = Some(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&get)).await.failure();
    assert!(is_batch_job_unavailable(&outage), "{outage}");

    // the session policy of a temporary credential denies what the plugin allows
    mode.store(ALLOW, Ordering::SeqCst);
    let limited = temporary_credentials(&server, "alice", "", Some(&allow(&["s3:PutObject"], &["arn:aws:s3:::*"]))).await;
    let error = Some(submitter_of(&server, &limited)).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&get)).await.failure();
    assert!(is_batch_job_authz_error(&error), "{error}");
    let put = request(policy::PUT_OBJECT_ACTION, "bucket", "key");
    Some(submitter_of(&server, &limited)).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&put)).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_principal_without_a_context_and_a_request_with_tags_that_do_not_parse_are_still_decided() {
    let server = TestServer::start("principal-no-context").await;
    let user = job_user(&server, "alice").await;
    let mut principal = Some(submitter_of(&server, &user)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    principal.ctx = None;
    let tagged = BatchAuthzRequest { tags: "not a tag string ===".into(), version_id: "v1".into(), ..request(policy::GET_OBJECT_ACTION, "bucket", "key") };

    principal.authorize(tagged.clone()).await.unwrap();

    assert!(principal.condition_values(&tagged).contains_key("versionid"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_whose_identity_cannot_be_read_is_an_outage_and_a_session_policy_that_is_no_policy_ends_the_job() {
    let (server, faults) = TestServer::start_faulty("principal-damaged").await;
    let ghost = BatchJobSubmitter { version: 1, type_: "user".into(), access_key: "ghost".into(), ..Default::default() };
    for drive in 0..4 {
        faults.inject(Rule::failing(Op::ReadXl, drive));
        faults.inject(Rule::failing(Op::ReadVersion, drive));
    }
    let outage = Some(ghost).principal(auth_of(&server), &Ctx::background()).await.failure();
    assert!(is_batch_job_unavailable(&outage), "{outage}");
    faults.clear();

    job_user(&server, "alice").await;
    // a token whose session policy claim is no text: it verifies, and what it claims cannot be decoded
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 3600));
    claims.insert("parent".into(), serde_json::json!("alice"));
    claims.insert(policy::SESSION_POLICY_NAME.into(), serde_json::json!(5));
    let mut broken = s3lite_services::internal::auth::create_new_credentials_with_metadata("tmp-no-policy", "temporary-secret-key", &mut claims, s3lite_testkit::services_server::ROOT_SECRET_KEY).expect("credentials");
    broken.parent_user = "alice".into();
    broken.claims = claims.into_iter().collect();
    iam_system(&server.app.iam).store().lock().await.iam_sts_accounts_map.insert(broken.access_key.clone(), UserIdentity { version: 1, credentials: broken.clone(), ..Default::default() });
    let error = Some(submitter_of(&server, &broken)).principal(auth_of(&server), &Ctx::background()).await.failure();
    assert!(is_batch_job_authz_error(&error), "{error}");
}
