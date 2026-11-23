//! Authorization of credentials whose rights come from elsewhere: users in groups, service accounts that inherit or narrow
//! the policy of their parent, and temporary credentials with a session policy; the explicit deny that any of them
//! carries, the candidate tags the unread-tags checks try and the claims of a session token.
use anyhow::{Error, anyhow};
use s3lite_iam::{AuthPorts, substitute_condition_variables};
use s3lite_iam::auth_handler_unread_tags::{
    MAX_EXISTING_TAG_CANDIDATES, authorize_request_with_tag_candidates,
    authorize_request_with_unread_tags, can_return_object_tags_header,
    combine_existing_object_tags, is_action_explicitly_denied_with,
    policy_existing_object_tags_with, session_policy_of, unique_existing_object_tag_maps,
};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, PolicyAdministration, PolicyAssignment,
    RequestAuthorizer, ServiceAccountAdministration, TemporaryCredentials,
};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_request_auth::authorize_request_with;
use s3lite_request_auth::auth_handler::get_claims_from_token_with;
use s3lite_s3client::pkg::{credentials, tags};
use s3lite_service_core::cmd::{AuthCtx, BUCKET_POLICY_CONFIG, BucketConfigUpdates, TagCtx, service};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_service_core::cmd::iam_support::SESSION_POLICY_NAME_EXTRACTED;
use s3lite_service_core::cmd::request_auth_types::get_claims_from_token_with_secret_with;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::support::{request_ctx, request_head, ObjectScope};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{TestServer, ROOT_SECRET_KEY};
use std::collections::HashMap;

fn document(effects: &[(&str, &[&str], &[&str])]) -> String {
    let statements: Vec<serde_json::Value> = effects.iter().map(|(effect, actions, resources)| serde_json::json!({"Effect": effect, "Action": actions, "Resource": resources})).collect();
    serde_json::json!({"Version": "2012-10-17", "Statement": statements}).to_string()
}

async fn named_policy(server: &TestServer, name: &str, text: &str) {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.set_policy(&Ctx::background(), name, policy::parse_config(text.as_bytes()).unwrap()).await.unwrap();
}

async fn map_policy(server: &TestServer, name: &str, is_group: bool, policy_name: &str) {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.policy_db_set(&Ctx::background(), MappedPolicyKey { name, user_type: REG_USER, is_group }, policy_name).await.unwrap();
}

/// The credentials of the stored identity of an account: unlike the ones a creation hands back, they carry the claims of the
/// verified token (a service account is recognized by its claims).
async fn stored(server: &TestServer, credentials: &auth::Credentials) -> auth::Credentials {
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let (identity, found) = iam_sys.check_key(&Ctx::background(), &credentials.access_key).await.unwrap();
    assert!(found, "{} is stored", credentials.access_key);
    identity.credentials
}

const BUCKET_OBJECTS: &[&str] = &["arn:aws:s3:::bucket/*"];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_group_applies_to_its_members() {
    let server = TestServer::start("derived-group").await;
    let auth = AuthCtx::of(server.app);
    let mut member = server.add_user("member", "membersecret1234567", None).await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    iam_sys.add_users_to_group(&Ctx::background(), "team", vec!["member".to_string()]).await.unwrap();
    named_policy(&server, "team-policy", &document(&[("Allow", &["s3:GetObject", "s3:PutObject"], BUCKET_OBJECTS), ("Deny", &["s3:PutObject"], &["arn:aws:s3:::bucket/locked/*"])])).await;
    map_policy(&server, "team", true, "team-policy").await;
    member.groups = vec!["team".to_string()];

    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&member, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION, TagCtx::default()).await);
    let locked = request_ctx(&member, false, ObjectScope::new("bucket", "locked/key"));
    assert!(is_action_explicitly_denied_with(&auth, &locked, &head, policy::PUT_OBJECT_ACTION, TagCtx::default()).await, "the deny of the group policy is found");

    let sets = iam_sys.policy_sets_for_explicit_deny(&member).await;
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].len(), 1, "the policies of the user and its groups are merged into one");
    let sets = iam_sys.unread_tag_policy_sets(&member).await;
    assert_eq!(sets[0].len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_without_a_policy_of_its_own_is_judged_like_its_parent() {
    let server = TestServer::start("derived-service-inherit").await;
    let auth = AuthCtx::of(server.app);
    let parent = server.add_user("parent", "parentsecret1234567", Some(&document(&[("Allow", &["s3:GetObject"], BUCKET_OBJECTS), ("Deny", &["s3:DeleteObject"], BUCKET_OBJECTS)]))).await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let (created, _) = iam_sys.new_service_account(&Ctx::background(), &parent.access_key, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let service = stored(&server, &created).await;
    assert!(service.is_service_account());

    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&service, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION, TagCtx::default()).await);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
    assert_eq!(iam_sys.policy_sets_for_explicit_deny(&service).await.len(), 1, "an inherited policy has no session set of its own");
    assert!(session_policy_of(&service, true).is_none());
    assert!(session_policy_of(&parent, false).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_with_a_session_policy_is_limited_by_both_policies() {
    let server = TestServer::start("derived-service-session").await;
    let auth = AuthCtx::of(server.app);
    let parent = server.add_user("parent2", "parentsecret1234567", Some(&document(&[("Allow", &["s3:*"], &["arn:aws:s3:::*"])]))).await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let session = policy::parse_config(document(&[("Allow", &["s3:GetObject"], BUCKET_OBJECTS), ("Deny", &["s3:PutObject"], BUCKET_OBJECTS)]).as_bytes()).unwrap();
    let opts = NewServiceAccountOpts { session_policy: Some(session), ..Default::default() };
    let (created, _) = iam_sys.new_service_account(&Ctx::background(), &parent.access_key, Vec::new(), opts).await.unwrap();
    // the stored identity carries the claims of the verified token: the session policy decoded
    let service = stored(&server, &created).await;

    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&service, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION).await, ERR_ACCESS_DENIED, "the session policy allows nothing else");
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION, TagCtx::default()).await, "the deny of the session policy is found");
    assert_eq!(iam_sys.policy_sets_for_explicit_deny(&service).await.len(), 2);
    assert_eq!(iam_sys.unread_tag_policy_sets(&service).await.len(), 2);
    assert!(session_policy_of(&service, true).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn temporary_credentials_are_judged_by_the_policy_mapped_to_them_and_their_session_policy() {
    let server = TestServer::start("derived-temp").await;
    let auth = AuthCtx::of(server.app);
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    named_policy(&server, "temp-policy", &document(&[("Allow", &["s3:GetObject", "s3:PutObject"], BUCKET_OBJECTS)])).await;
    let session = document(&[("Allow", &["s3:GetObject"], BUCKET_OBJECTS)]);
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 3600));
    claims.insert("parent".into(), serde_json::json!("some-sso-user"));
    claims.insert(policy::SESSION_POLICY_NAME.into(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode(session.as_bytes())));
    let mut temporary = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    temporary.parent_user = "some-sso-user".to_string();
    temporary.claims = get_claims_from_token_with(&auth, &temporary.session_token).unwrap().into_iter().collect();
    iam_sys.set_temp_user(&Ctx::background(), &temporary.access_key, temporary.clone(), "temp-policy").await.unwrap();
    assert!(temporary.is_temp());

    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&temporary, false, ObjectScope::new("bucket", "key"));
    let _ = authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await;
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
    assert!(session_policy_of(&temporary, true).is_some(), "a temporary credential carries its session policy");
    assert!(session_policy_of(&temporary, false).is_none(), "a credential that derives from nobody has none");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_credentials_and_their_children_have_no_policy_sets() {
    let server = TestServer::start("derived-root").await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let root = server.app.iam.active_cred.read().clone();
    let sets = iam_sys.policy_sets_for_explicit_deny(&root).await;
    assert_eq!(sets.len(), 1);
    assert!(sets[0].is_empty());
    let (created, _) = iam_sys.new_service_account(&Ctx::background(), &root.access_key, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let child = stored(&server, &created).await;
    assert!(iam_sys.policy_sets_for_explicit_deny(&child).await[0].is_empty());
    assert!(iam_sys.unread_tag_policy_sets(&child).await[0].is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_without_a_mapping_or_an_unknown_one_has_nothing_to_deny_with() {
    let server = TestServer::start("derived-gone").await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let nobody = server.add_user("nobody", "nobodysecret1234567", None).await;
    assert!(iam_sys.policy_sets_for_explicit_deny(&nobody).await[0].is_empty());
    assert!(iam_sys.unread_tag_policy_sets(&nobody).await[0].is_empty());
    // a mapping cannot name a policy that does not exist
    let key = MappedPolicyKey { name: "nobody", user_type: REG_USER, is_group: false };
    assert!(iam_sys.policy_db_set(&Ctx::background(), key, "no-such-policy").await.is_err());
    // a user the IAM does not know
    let stranger = auth::Credentials { access_key: "stranger".into(), secret_key: "strangersecret12345".into(), ..Default::default() };
    assert!(iam_sys.policy_sets_for_explicit_deny(&stranger).await[0].is_empty());
}

/// The policy of the user whose tag candidates the tests below derive: two grants that need tags and a deny on a tag.
fn tag_conditions_policy() -> String {
    serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": BUCKET_OBJECTS,
         "Condition": {"StringEquals": {"s3:ExistingObjectTag/team": "blue", "s3:ExistingObjectTag/tier": "gold"}}},
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": BUCKET_OBJECTS,
         "Condition": {"StringLike": {"s3:ExistingObjectTag/env": "prod*"}}},
        {"Effect": "Deny", "Action": ["s3:GetObject"], "Resource": BUCKET_OBJECTS,
         "Condition": {"StringEquals": {"s3:ExistingObjectTag/legal": "hold"}}},
    ]})
    .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_an_unread_object_might_carry_are_derived_from_the_conditions_of_the_policies() {
    let server = TestServer::start("derived-tags").await;
    let auth = AuthCtx::of(server.app);
    let text = tag_conditions_policy();
    let user = server.add_user("tagger", "taggersecret1234567", Some(&text)).await;
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&user, false, ObjectScope::new("bucket", "key"));

    let candidates = policy_existing_object_tags_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await;
    assert!(candidates.iter().any(|tags| tags.contains("team=blue") && tags.contains("tier=gold")), "{candidates:?}");
    assert!(candidates.iter().any(|tags| tags.contains("env=prod")), "{candidates:?}");
    assert!(candidates.iter().all(|tags| !tags.contains("legal=hold")), "a tag that triggers a deny is not a candidate: {candidates:?}");
    assert!(candidates.len() <= MAX_EXISTING_TAG_CANDIDATES);

    // the grant needs tags: without them the request is denied, the candidates find one that passes
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_request_with_tag_candidates(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ERR_ACCESS_DENIED).await, ERR_NONE);
    let unread = anyhow!("storage failure");
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, &unread).await, ERR_NONE);
    let missing = Error::new(ObjectNotFound::default());
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, &missing).await, ERR_ACCESS_DENIED, "a client error is not a reason to guess");
    let allowed_head = request_head("PUT", "/bucket/key");
    assert_eq!(authorize_request_with_tag_candidates(&auth, &ctx, &allowed_head, policy::PUT_OBJECT_ACTION, ERR_ACCESS_DENIED).await, ERR_ACCESS_DENIED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_an_object_are_returned_only_to_a_caller_who_may_read_them() {
    let server = TestServer::start("derived-tags-header").await;
    let auth = AuthCtx::of(server.app);
    let text = tag_conditions_policy();
    let user = server.add_user("tagger", "taggersecret1234567", Some(&text)).await;
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&user, false, ObjectScope::new("bucket", "key"));

    // whether the tags of an object may be returned to this caller
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "team=blue&tier=gold").await, "this caller may not read tags");
    let reader = server.add_user("tagreader", "tagreadersecret12345", Some(&document(&[("Allow", &["s3:GetObjectTagging"], BUCKET_OBJECTS), ("Deny", &["s3:GetObjectVersionTagging"], BUCKET_OBJECTS)]))).await;
    let reader_ctx = request_ctx(&reader, false, ObjectScope::new("bucket", "key"));
    assert!(can_return_object_tags_header(&auth, &reader_ctx, &head, "", "a=b").await);
    assert!(!can_return_object_tags_header(&auth, &reader_ctx, &head, "v1", "a=b").await, "the version action is denied explicitly");
    let no_info = can_return_object_tags_header(&auth, &Ctx::background(), &head, "", "a=b").await;
    assert!(!no_info);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_anonymous_caller_gets_the_tag_candidates_of_the_bucket_policy() {
    let server = TestServer::start("derived-anon-tags").await;
    server.make_bucket("public").await;
    let auth = AuthCtx::of(server.app);
    let text = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::public/*"],
         "Condition": {"StringEquals": {"s3:ExistingObjectTag/visibility": "public"}}},
    ]})
    .to_string();
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), "public", BUCKET_POLICY_CONFIG, text.into_bytes()).await.unwrap();
    let head = request_head("GET", "/public/key");
    let ctx = request_ctx(&auth::Credentials::default(), false, ObjectScope::new("public", "key"));
    let candidates = policy_existing_object_tags_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await;
    assert!(candidates.iter().any(|tags| tags.contains("visibility=public")), "{candidates:?}");
    assert_eq!(authorize_request_with_tag_candidates(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ERR_ACCESS_DENIED).await, ERR_NONE);
    // a bucket without a policy has no candidates
    let other = request_ctx(&auth::Credentials::default(), false, ObjectScope::new("nopolicy", "key"));
    assert!(policy_existing_object_tags_with(&auth, &other, &head, policy::GET_OBJECT_ACTION).await.is_empty());
    assert!(policy_existing_object_tags_with(&auth, &Ctx::background(), &head, policy::GET_OBJECT_ACTION).await.is_empty());
}

#[test]
fn the_tag_combinations_of_several_policy_sets_are_crossed_and_capped() {
    let tags = |pairs: &[(&str, &str)]| -> HashMap<String, String> { pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect() };
    assert!(combine_existing_object_tags(Vec::new()).is_empty());
    assert!(combine_existing_object_tags(vec![Vec::new()]).is_empty(), "the empty tag set was authorized already");
    let combined = combine_existing_object_tags(vec![vec![tags(&[("a", "1")])], vec![tags(&[("b", "2")]), tags(&[("a", "9")])]]);
    assert!(combined.iter().any(|text| text.contains("a=1") && text.contains("b=2")), "{combined:?}");
    assert!(combined.iter().any(|text| text == "a=1"), "{combined:?}");

    let many: Vec<HashMap<String, String>> = (0..100).map(|index| tags(&[("key", &format!("value{index}"))])).collect();
    assert!(combine_existing_object_tags(vec![many.clone()]).len() <= MAX_EXISTING_TAG_CANDIDATES);
    // invalid tags are dropped; duplicates are kept once
    let unique = unique_existing_object_tag_maps(vec![tags(&[("a", "1")]), tags(&[("a", "1")]), tags(&[("", "empty key")])]);
    assert_eq!(unique.len(), 1);
    assert_eq!(substitute_condition_variables("${aws:username}-${aws:userid}", &HashMap::from([("username".to_string(), vec!["alice".to_string()])])), "alice-${aws:userid}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_token_is_decoded_with_the_secret_of_the_server_and_a_broken_session_policy_refused() {
    let server = TestServer::start("derived-claims").await;
    let auth = AuthCtx::of(server.app);
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 3600));
    claims.insert(policy::SESSION_POLICY_NAME.into(), serde_json::json!("!!! not base64 !!!"));
    let broken = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    assert!(get_claims_from_token_with(&auth, &broken.session_token).is_err());

    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 3600));
    claims.insert(policy::SESSION_POLICY_NAME.into(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode(b"{}")));
    let fine = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    let decoded = get_claims_from_token_with(&auth, &fine.session_token).unwrap();
    assert_eq!(decoded.get(SESSION_POLICY_NAME_EXTRACTED.as_str()).and_then(|value| value.as_str()), Some("{}"));
    assert!(get_claims_from_token_with(&auth, "not a token").is_err());
    // another secret than the one of the server does not verify
    let foreign = auth::get_new_credentials_with_metadata(&mut serde_json::Map::from_iter([("exp".to_string(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 60))]), "some-other-secret").unwrap();
    assert!(get_claims_from_token_with(&auth, &foreign.session_token).is_err());
    assert!(get_claims_from_token_with_secret_with(&auth, &foreign.session_token, ROOT_SECRET_KEY).is_err(), "the fallback to the secret of the server is for another secret only");
}
