//! The less travelled paths of the authorization: tags that may be returned, explicit denies of tag reads, grants that need
//! conditions the job cannot meet, roles and claims as the source of policies, and a server whose IAM is not up.
use anyhow::anyhow;
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys;
use s3lite_iam::{AuthPorts, new_iam_handle, substitute_condition_variables};
use s3lite_iam::auth_handler_unread_tags::{
    MAX_EXISTING_TAG_CANDIDATES, authorize_request_with_unread_tags,
    authorize_versioned_request_with_potential_tags, authorize_versioned_request_with_unread_tags,
    can_potentially_allow_action_with, can_return_object_tags_header, combine_existing_object_tags,
    existing_object_tags_candidates_for, is_action_explicitly_denied_with,
    policy_existing_object_tags_with,
};
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::hubs::iam::ServiceAccountAdministration;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_s3client::pkg::tags;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BUCKET_POLICY_CONFIG, BucketConfigUpdates, BucketMetadataRegistry, ObjRef,
    TagCtx, document,
};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use s3lite_types::reloc::iam::NewServiceAccountOpts;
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
use crate::support::{request_ctx, request_head, signed_head, ObjectScope};
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_services::pkg::policy::condition;
use s3lite_testkit::services_server::{TestServer, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use std::collections::HashMap;

const OBJECTS: &[&str] = &["arn:aws:s3:::bucket/*"];

fn statements(list: serde_json::Value) -> String {
    serde_json::json!({"Version": "2012-10-17", "Statement": list}).to_string()
}

fn allow(actions: &[&str]) -> serde_json::Value {
    serde_json::json!({"Effect": "Allow", "Action": actions, "Resource": OBJECTS})
}

fn conditions_of(effect: &str, condition: serde_json::Value) -> condition::Functions {
    let text = statements(serde_json::json!([{"Effect": effect, "Action": ["s3:GetObject"], "Resource": OBJECTS, "Condition": condition}]));
    policy::parse_config(text.as_bytes()).unwrap().statements[0].conditions.clone()
}

// ----------------------------------------------------------------------------- tags that may be returned

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_an_object_are_returned_only_to_a_caller_that_may_read_them() {
    let server = TestServer::start("gaps-return-tags").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/bucket/key");

    let denied = server.add_user("denytags", "denytagssecret12345", Some(&statements(serde_json::json!([allow(&["s3:*"]), {"Effect": "Deny", "Action": ["s3:GetObjectTagging"], "Resource": OBJECTS}])))).await;
    let ctx = request_ctx(&denied, false, ObjectScope::new("bucket", "key"));
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "a=b").await, "an explicit deny of the tag read");

    // a version request that is not denied for the version goes on to the authorization
    let reader = server.add_user("readtags", "readtagssecret12345", Some(&statements(serde_json::json!([allow(&["s3:GetObjectTagging", "s3:GetObjectVersionTagging"])])))).await;
    let ctx = request_ctx(&reader, false, ObjectScope::new("bucket", "key"));
    assert!(can_return_object_tags_header(&auth, &ctx, &head, "v1", "a=b").await);

    // a signed request of a caller who may replicate tags only
    let replicator = server.add_user("replicatetags", "replicatetagssecret1", Some(&statements(serde_json::json!([allow(&["s3:ReplicateTags"])])))).await;
    let ctx = request_ctx(&replicator, false, ObjectScope::new("bucket", "key"));
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "a=b").await, "an unsigned request has no replication right");
    let signed = signed_head("GET", "/bucket/key", b"", ("replicatetags", "replicatetagssecret1", ""), "s3");
    assert!(can_return_object_tags_header(&auth, &ctx, &signed, "", "a=b").await);
    let anonymous = request_ctx(&auth::Credentials::default(), false, ObjectScope::new("bucket", "key"));
    assert!(!can_return_object_tags_header(&auth, &anonymous, &signed, "", "a=b").await, "an anonymous caller has no replication right");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_allowed_request_needs_no_candidate_tags_and_candidates_that_do_not_help_leave_it_denied() {
    let server = TestServer::start("gaps-candidates").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/bucket/key");
    let document = statements(serde_json::json!([
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": OBJECTS,
         "Condition": {"StringEquals": {"s3:ExistingObjectTag/team": "blue"}, "Bool": {"aws:SecureTransport": "true"}}},
        {"Effect": "Allow", "Action": ["s3:PutObject"], "Resource": OBJECTS},
        {"Effect": "Deny", "Action": ["s3:DeleteObject"], "Resource": OBJECTS},
    ]));
    let user = server.add_user("candidates", "candidatessecret1234", Some(&document)).await;
    let ctx = request_ctx(&user, false, ObjectScope::new("bucket", "key"));

    let failure = anyhow!("storage failure");
    // allowed without tags: nothing is guessed
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION, &failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (policy::PUT_OBJECT_ACTION, ""), &failure).await, ERR_NONE);
    // the candidate tags are found but the other condition (a TLS request) cannot be met on this head
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, &failure).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "")).await, ERR_ACCESS_DENIED);
    // a deny statement without tag conditions asks for no tags; an action no statement names has no candidates
    assert!(policy_existing_object_tags_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION).await.is_empty());
    assert!(policy_existing_object_tags_with(&auth, &ctx, &head, policy::LIST_BUCKET_ACTION).await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_could_be_allowed_once_the_conditions_are_known_is_told_so() {
    let server = TestServer::start("gaps-could-allow").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/bucket/key");
    let target = ObjRef { bucket: "bucket", object: "key" };
    let conditional = statements(serde_json::json!([
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": OBJECTS, "Condition": {"StringEquals": {"s3:ExistingObjectTag/team": "blue"}}},
    ]));
    let user = server.add_user("conditional", "conditionalsecret123", Some(&conditional)).await;
    let ctx = request_ctx(&user, false, ObjectScope::new("bucket", "key"));
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, target).await, "the tag decides");
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION, target).await, "no statement names the action");

    // a child of the root user has no policy of its own and may do what the root may
    let root = server.app.iam.active_cred.read().clone();
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let (child, _) = iam_sys.new_service_account(&Ctx::background(), &root.access_key, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let ctx = request_ctx(&child, false, ObjectScope::new("bucket", "key"));
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, target).await);

    // anonymous: only the allow statements of the bucket policy count, with their conditions ignored
    server.make_bucket("public").await;
    let anonymous = request_ctx(&auth::Credentials::default(), false, ObjectScope::new("public", "key"));
    let public_target = ObjRef { bucket: "public", object: "key" };
    assert!(!can_potentially_allow_action_with(&auth, &anonymous, &head, policy::GET_OBJECT_ACTION, public_target).await, "no bucket policy");
    let policy_text = statements(serde_json::json!([
        {"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::public/*"], "Condition": {"IpAddress": {"aws:SourceIp": "192.0.2.0/24"}}},
        {"Effect": "Deny", "Principal": "*", "Action": ["s3:PutObject"], "Resource": ["arn:aws:s3:::public/*"]},
    ]));
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    metadata.update(&Ctx::background(), "public", BUCKET_POLICY_CONFIG, policy_text.into_bytes()).await.unwrap();
    assert!(can_potentially_allow_action_with(&auth, &anonymous, &head, policy::GET_OBJECT_ACTION, public_target).await);
    assert!(!can_potentially_allow_action_with(&auth, &anonymous, &head, policy::PUT_OBJECT_ACTION, public_target).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_whose_iam_is_not_up_denies_nothing_explicitly_and_may_allow_anything() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    *bare.iam.active_cred.write() = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    *bare.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(bare)));
    *bare.buckets.bucket_metadata_sys.write() = Some(std::sync::Arc::new(new_bucket_metadata_sys(bare)));
    let auth = AuthCtx::of(bare);
    let head = request_head("GET", "/bucket/key");
    let user = auth::Credentials { access_key: "someone".into(), secret_key: "somesecret123456789".into(), ..Default::default() };
    let ctx = request_ctx(&user, false, ObjectScope::new("bucket", "key"));
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "bucket", object: "key" }).await);
    assert!(policy_existing_object_tags_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await.is_empty());
}

// ----------------------------------------------------------------------------- where policies come from

// ----------------------------------------------------------------------------- tags the conditions ask for

#[test]
fn conditions_that_name_no_tag_ask_for_no_tag_and_unsatisfiable_ones_have_no_candidate() {
    let values: HashMap<String, Vec<String>> = HashMap::new();
    let transport = conditions_of("Allow", serde_json::json!({"Bool": {"aws:SecureTransport": "true"}}));
    assert!(existing_object_tags_candidates_for(policy::ALLOW, &transport, &values).is_empty());
    let unsatisfiable = conditions_of("Allow", serde_json::json!({"StringEquals": {"s3:ExistingObjectTag/team": "blue"}, "StringNotEquals": {"s3:ExistingObjectTag/team": "blue"}}));
    assert!(existing_object_tags_candidates_for(policy::ALLOW, &unsatisfiable, &values).is_empty());
    let tagged = conditions_of("Deny", serde_json::json!({"StringEquals": {"s3:ExistingObjectTag/team": "blue"}}));
    let avoiding = existing_object_tags_candidates_for(policy::DENY, &tagged, &values);
    assert!(avoiding.iter().all(|tags| tags.get("team").map(String::as_str) != Some("blue")), "{avoiding:?}");
}

#[test]
fn a_condition_with_many_values_yields_a_bounded_number_of_candidates() {
    let values: Vec<String> = (0..100).map(|index| format!("value{index}")).collect();
    let many = conditions_of("Allow", serde_json::json!({"StringEquals": {"s3:ExistingObjectTag/team": values}}));
    let candidates = existing_object_tags_candidates_for(policy::ALLOW, &many, &HashMap::new());
    assert!(!candidates.is_empty() && candidates.len() <= MAX_EXISTING_TAG_CANDIDATES, "{}", candidates.len());
}

#[test]
fn tag_sets_that_together_are_not_valid_tags_are_left_out_of_the_combinations() {
    let sets: Vec<Vec<HashMap<String, String>>> = (0..12).map(|index| vec![HashMap::from([(format!("key{index}"), "value".to_string())])]).collect();
    let combined = combine_existing_object_tags(sets);
    assert!(combined.iter().all(|text| text.split('&').count() <= 10), "{combined:?}");
    assert!(!combined.is_empty());
}

#[test]
fn a_variable_without_a_replacement_stays_in_the_text() {
    let values = HashMap::from([("username".to_string(), Vec::new()), ("userid".to_string(), vec![String::new()])]);
    assert_eq!(substitute_condition_variables("${aws:username}/${aws:userid}", &values), "${aws:username}/${aws:userid}");
}
