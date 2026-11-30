//! The rewrite of one version under its write lock: what a rotation reads, how it re-seals the key, and what it writes
//! back. The object layer is the batch double; the KMS is the builtin key of the server.
#![warn(unused_must_use)]

use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::internal::{auth, kms};
use crate::internal::crypto::Type as _;
use crate::internal::http as xhttp;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, UserIdentity, is_batch_job_authz_error, is_err_object_locked, new_batch_job_submitter_with};

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// The policy of the submitter: it may read a version and write it back.
fn allow_rotation() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document")
}

// A process state that can seal a key: the builtin KMS, and IAM that answers for the submitter.
fn app_with(policies: TestBatchPolicies) -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(policies));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key")));
    app
}

fn rotation() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 { bucket: "photos".to_string(), ..Default::default() }
}

fn submitter_of(app: &'static AppState) -> BatchJobSubmitter {
    new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential")
}

// The metadata of a version sealed the way the server seals one.
async fn sealed_metadata(app: &'static AppState, object: &str, body: &[u8], kind: &'static dyn crypto::Type, key_id: &str, context: kms::Context) -> HashMap<String, String> {
    let mut metadata = HashMap::new();
    let ctx = Ctx::background();
    let content = Box::new(std::io::Cursor::new(body.to_vec()));
    let request = SealRequest { kind: Some(kind), key_id, key: &[], bucket: "photos", object, crypto_ctx: context };
    let (_encrypting, _object_key) = new_encrypt_reader(app.host_ports(), &ctx.to_token(), content, request, &mut metadata).await.expect("the server seals a key for the object");
    metadata
}

struct Fixture {
    store: Arc<BatchObjects>,
    submitter: BatchJobSubmitter,
    app: &'static AppState,
}

// A store holding one SSE-S3 version of `a.jpg`, sealed by this server, and a submitter allowed to rotate it.
async fn fixture(legacy: bool) -> Fixture {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let body = b"rotate me";
    let sealed = sealed_metadata(app, "a.jpg", body, &crypto::S3, "", kms::Context::default()).await;
    let store = Arc::new(BatchObjects::default());
    let stored = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), user_defined: sealed, legacy, ..Default::default() };
    store.versions.lock().unwrap().insert("a.jpg".to_string(), stored);
    store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());
    Fixture { store, submitter: submitter_of(app), app }
}

#[test]
fn the_write_of_a_rotation_targets_the_version_it_read_and_takes_no_lock_of_its_own() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let rotate = rotation();
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: true, version_suspended: false };

    let options = rewrite.options_of("v-1");
    assert_eq!(options.version_id, "v-1", "the rewrite addresses the very version that was read");
    assert!(options.versioned, "a versioned bucket is written as a version");
    assert!(options.no_lock, "the rotation holds the name lock itself; the write must not take another one");
    assert!(!options.version_suspended);
    assert!(rewrite.pools().is_none(), "a deployment without a pools layer has one copy of the version");

    let suspended = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: true };
    let options = suspended.options_of("");
    assert!(options.version_suspended && !options.versioned, "a suspended bucket is written without a new version");
    assert_eq!(options.version_id, "");
}

#[tokio::test]
async fn an_sse_kms_version_that_is_given_no_new_context_keeps_the_one_it_was_sealed_with() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: true, versioned: false, version_suspended: false };

    let context = kms::Context::from([("project".to_string(), "alpha".to_string())]);
    let sealed = sealed_metadata(app, "a.jpg", b"sealed by name", &crypto::S3KMS, "batch-key", context).await;
    let mut plan = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo { name: "a.jpg".to_string(), user_defined: sealed, ..Default::default() }, pool: -1, encryption: NewEncryption { kms_target: true, key_id: "batch-key".to_string(), context: kms::Context::default(), replace_context: false } };
    rewrite.carry_over_kms_context(&mut plan).expect("the stored context reads back");
    assert_eq!(plan.encryption.context.0.get("project").map(String::as_str), Some("alpha"), "a rotation that names no context keeps the one the object has");

    let mut replacing = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo::default(), pool: -1, encryption: NewEncryption { kms_target: true, key_id: String::new(), context: kms::Context::default(), replace_context: true } };
    rewrite.carry_over_kms_context(&mut replacing).expect("a replacement context needs nothing carried over");
    assert!(replacing.encryption.context.0.is_empty(), "a context given by the job replaces the stored one");

    let plain = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };
    let mut sse_s3 = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo::default(), pool: -1, encryption: NewEncryption { kms_target: false, key_id: String::new(), context: kms::Context::default(), replace_context: false } };
    plain.carry_over_kms_context(&mut sse_s3).expect("an SSE-S3 target has no context at all");
    assert!(sse_s3.encryption.context.0.is_empty());
}

#[tokio::test]
async fn a_version_under_a_legal_hold_is_left_exactly_as_it_is() {
    let Fixture { store, submitter, app } = fixture(false).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let mut held = store.versions.lock().unwrap().get("a.jpg").expect("the version is there").clone();
    held.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", held, -1).await.unwrap_err();
    assert!(is_err_object_locked(&error), "a protected version is not rewritten: {error}");
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written for a protected version");
}

#[tokio::test]
async fn a_rotation_the_submitter_may_not_do_is_refused_before_anything_is_read() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let store = Arc::new(BatchObjects::default());
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() }, -1).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "the submitter decides what the job may do: {error}");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_rotation_reads_the_version_and_copies_it_back_with_a_new_key() {
    let Fixture { store, submitter, app } = fixture(false).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let before = store.versions.lock().unwrap().get("a.jpg").expect("the version is there").user_defined.clone();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("the version is rewritten with a new key");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["a.jpg?v-1".to_string()], "the version is read once, by the id the walk listed");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "the rotation writes the version once, in place");
    let (destination, written, destination_options) = &copies[0];
    assert_eq!(destination, "a.jpg", "the copy replaces the object it came from");
    assert_eq!(destination_options.version_id, "v-1", "the new copy keeps the version id");
    assert!(written.key_rotation, "the store is told this is a key rotation, not a new object");
    assert!(written.metadata_only, "the data of a modern version is not read again");
    assert!(crypto::S3.is_encrypted(&written.user_defined), "the version is still SSE-S3");
    assert_ne!(written.user_defined.get(crypto::META_SEALED_KEY_S3), before.get(crypto::META_SEALED_KEY_S3), "the object key is sealed again, with a fresh seal");
}

#[tokio::test]
async fn a_version_whose_data_is_sealed_the_old_way_is_read_and_written_again() {
    let Fixture { store, submitter, app } = fixture(true).await;
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("the data of a legacy version is encrypted again");

    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload of a legacy version has to be read");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1);
    let (_, written, _) = &copies[0];
    assert!(!written.metadata_only, "the payload changed, so this is not a metadata-only write");
    assert!(written.key_rotation);
    assert!(written.put_obj_reader.is_some(), "the re-encrypted payload travels with the copy");
    assert!(crypto::S3.is_encrypted(&written.user_defined));
}

#[tokio::test]
async fn a_store_that_refuses_the_copy_ends_the_rotation_with_that_error() {
    let Fixture { store, submitter, app } = fixture(false).await;
    store.bad_copies.lock().unwrap().insert("a.jpg".to_string());
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert_eq!(error.to_string(), "the store refused the copy", "the write failure is reported as it is: {error}");
}

#[tokio::test]
async fn a_version_that_cannot_be_read_never_reaches_the_rewrite() {
    let Fixture { store, submitter, app } = fixture(false).await;
    store.bad_infos.lock().unwrap().insert("a.jpg".to_string());
    let rotate = rotation();
    let ctx = Ctx::background();
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert_eq!(error.to_string(), "the version cannot be read", "the rotation stops where the read stops: {error}");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_version_that_is_not_in_the_store_at_all_is_reported_as_missing() {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: false, version_suspended: false };
    let listed = ObjectInfo { name: "gone.jpg".to_string(), ..Default::default() };

    let error = rewrite.run(&submitter, &listed).await.unwrap_err();
    assert!(error.to_string().contains("gone.jpg"), "the walk listed a version the store no longer has: {error}");
    assert_eq!(*store.infos_read.lock().unwrap(), vec!["gone.jpg?".to_string()]);
}
