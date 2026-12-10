use super::*;

#[tokio::test]
async fn a_rotation_that_names_a_kms_key_re_seals_the_version_with_that_key() {
    let app = app_with(TestBatchPolicies::default());
    // A builtin KMS answers only for the id it was built with, so this server holds the key under its ARN.
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("arn:aws:kms:eu-west-1:1:key/batch-key", &[7u8; 32]).expect("a builtin KMS key named by its ARN")));
    let store = BatchObjects::default();
    let ctx = Ctx::background();
    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let arn = BatchJobKeyRotateV1 {
        bucket: "photos".to_string(),
        encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "arn:aws:kms:eu-west-1:1:key/batch-key".to_string(), context },
        ..Default::default()
    };
    let rewrite = ObjectRewrite { rotate: &arn, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };

    let encryption = rewrite.new_encryption().await.expect("the builtin KMS answers for the key the job names");
    assert!(encryption.kms_target, "an SSE-KMS target seals the object key with the KMS");
    assert_eq!(encryption.key_id, "eu-west-1:1:key/batch-key", "the ARN prefix is dropped from the id stored with the version");
    assert_eq!(encryption.context.0.get("team").map(String::as_str), Some("blue"), "the context of the job becomes the associated data of the new key");
    assert!(encryption.replace_context, "a job that names a context replaces the one the version has");

    let bare = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), ..Default::default() }, ..Default::default() };
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key named by its id")));
    let bare = ObjectRewrite { rotate: &bare, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };
    let encryption = bare.new_encryption().await.expect("a bare key id is a key id");
    assert_eq!(encryption.key_id, "batch-key", "a key id without the ARN prefix is kept as it is");
    assert!(encryption.context.0.is_empty(), "a job that names no context keeps the one the version has");
    assert!(!encryption.replace_context);
}

#[tokio::test]
async fn the_version_a_re_encrypted_copy_is_written_under_follows_the_versioning_of_its_bucket() {
    let app = app_with(TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() });
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let body = b"rotate me";

    for (versioned, suspended, expected) in [(true, false, NULL_VERSION_ID), (false, true, NULL_VERSION_ID), (false, false, "")] {
        let store = Arc::new(BatchObjects::default());
        store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());
        let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned, version_suspended: suspended };
        let current = ObjectInfo { name: "a.jpg".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

        rewrite.rewrite(&submitter, "a.jpg", current, -1).await.unwrap_or_else(|error| panic!("a legacy version with no version id of its own is re-encrypted and written back: {error}"));

        let copies = store.copies.lock().unwrap().clone();
        assert_eq!(copies.len(), 1, "the copy is written once");
        assert_eq!(copies[0].2.version_id, expected, "a versioned bucket (versioned:{versioned}, suspended:{suspended}) writes the copy of a key with no version id under {:?}", copies[0].2.version_id);
    }
}

#[tokio::test]
async fn a_version_no_pool_names_is_read_and_rewritten_by_the_object_layer_although_a_pool_layer_is_there() {
    // `batch_rotate_read` hands back pool -1 when the pool layer has no copy of the version to read (see
    // batch_rotate_tests). The rotation then works on the merged version through the object layer.
    let body = b"rotate me outside a pool";
    let pools = pool_layer(body, false);
    let app = app_with_pools(&pools);
    let sealed = sealed_metadata(app, "a.jpg", body, &crypto::S3, "", kms::Context::default()).await;
    let store = Arc::new(BatchObjects::default());
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), user_defined: sealed, legacy: true, ..Default::default() };
    store.versions.lock().unwrap().insert("a.jpg".to_string(), current.clone());
    store.documents.lock().unwrap().insert("a.jpg".to_string(), body.to_vec());

    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect("the object layer answers for a version no pool holds");

    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload of the legacy copy is opened through the object layer");
    assert!(pools.opened.lock().unwrap().is_empty(), "no pool is opened for a copy it does not name");
    let copies = store.copies.lock().unwrap().clone();
    assert_eq!(copies.len(), 1, "the rewrite goes back the same way the read came");
    assert!(pools.rewritten.lock().unwrap().is_empty(), "nothing is written into a pool for this version");
    assert!(!copies[0].1.metadata_only && copies[0].1.key_rotation, "the data of the copy was encrypted again");
}

#[tokio::test]
async fn the_run_of_a_rotation_rewrites_the_copy_the_pools_layer_names() {
    let body = b"rotate me in pool 3";
    let pooled = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };
    let pools = pool_layer_reading(body, false, Some((pooled, 3)));
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let listed = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };

    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    rewrite.run(&submitter, &listed).await.expect("a run reads the copy the pools name and rewrites it there");

    let opened = pools.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1, "the payload is opened from the pool the read named");
    assert_eq!((opened[0].0, opened[0].1.as_str(), opened[0].2.as_str()), (3, "photos", "a.jpg"), "the pool that holds the copy is opened, not the one the routing of the key returns");
    assert!(opened[0].3.no_audit_log, "the copy of a run is read without an audit entry");
    let written = pools.rewritten.lock().unwrap().clone();
    assert_eq!(written.len(), 1, "the rewrite goes back into the pool whose copy was read");
    assert_eq!((written[0].0, written[0].3.key_rotation), (3, true), "the pool is told the copy of pool 3 is a rotated key");
    assert!(store.reads.lock().unwrap().is_empty() && store.infos_read.lock().unwrap().is_empty(), "the pools answered the read, so the object layer was never asked: {:?} {:?}", store.reads.lock().unwrap(), store.infos_read.lock().unwrap());
}

#[tokio::test]
async fn a_legacy_version_whose_payload_cannot_be_read_is_never_written_again() {
    let Fixture { store, submitter, app } = fixture(true).await;
    store.bad_reads.lock().unwrap().insert("a.jpg".to_string());
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a payload that cannot be opened cannot be encrypted again");
    assert_eq!(error.to_string(), "metadata read failed", "the read of the payload is what failed: {error}");
    assert_eq!(*store.reads.lock().unwrap(), vec!["a.jpg".to_string()], "the payload was opened once");
    assert!(store.copies.lock().unwrap().is_empty(), "nothing is written for a version whose payload could not be read");
}

#[tokio::test]
async fn an_sse_kms_rotation_that_cannot_read_the_context_of_a_version_leaves_it_alone() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: true, versioned: false, version_suspended: false };
    let encryption = rewrite.new_encryption().await.expect("a job that names no key keeps the one the version has");
    let mut plan = RewritePlan { destination: ObjectOptions::default(), object: ObjectInfo { name: "a.jpg".to_string(), ..Default::default() }, pool: -1, encryption };

    let error = rewrite.reencrypt_data(&mut plan).await.expect_err("an SSE-KMS rotation keeps the context stored with the version, and this version stores no encryption metadata at all");
    assert!(!error.to_string().is_empty(), "the stored metadata says what it is missing: {error}");
    assert!(store.reads.lock().unwrap().is_empty(), "the payload of a version whose context cannot be read is never opened");
}

#[tokio::test]
async fn a_metadata_rotation_a_deployment_without_a_kms_cannot_finish_is_reported() {
    let Fixture { store, submitter, app } = fixture(false).await;
    *app.cells.cfg.kms.write() = None;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("without a KMS the server cannot re-seal the key of a version");
    assert!(s3lite_errkit::has(&error, &crate::EncryptionError::KMSNotConfigured), "the missing KMS is what the rotation reports: {error}");
    assert!(store.copies.lock().unwrap().is_empty(), "a version whose metadata cannot be rotated is not written again");
}

#[tokio::test]
async fn a_rewrite_that_cannot_resolve_the_identity_that_submitted_the_job_touches_nothing() {
    let Fixture { store, mut submitter, app } = fixture(false).await;
    submitter.version = 999;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");

    let rotate = rotation();
    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a job kept in a submitter format this server does not know acts as nobody");
    assert!(error.to_string().contains("unsupported batch job submitter version 999"), "the job is told to submit again: {error}");
    assert!(store.reads.lock().unwrap().is_empty() && store.copies.lock().unwrap().is_empty(), "an unresolved submitter reads and writes nothing");
}

#[tokio::test]
async fn a_rotation_naming_a_key_whose_context_is_not_a_stored_map_is_refused() {
    let app = app_with(TestBatchPolicies::default());
    let rotate = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() }, ..Default::default() };
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &store, app, sse_kms: false, versioned: false, version_suspended: false };

    let error = match rewrite.new_encryption().await {
        Ok(_) => panic!("the context of a job is stored base64 encoded, so it has to decode"),
        Err(error) => error,
    };
    assert!(!error.to_string().is_empty(), "the decode error is what the worker is told: {error}");
}

#[tokio::test]
async fn a_rotation_whose_new_key_is_refused_never_opens_the_payload_of_a_version() {
    let Fixture { store, submitter, app } = fixture(true).await;
    let current = store.versions.lock().unwrap().get("a.jpg").cloned().expect("the version of the fixture");
    let rotate = BatchJobKeyRotateV1 { bucket: "photos".to_string(), encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() }, ..Default::default() };

    let ctx = Ctx::background();
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, -1).await.expect_err("a plan without a usable new key is never built");
    assert!(!error.to_string().is_empty(), "the refusal of the key is what the worker reports: {error}");
    assert!(store.reads.lock().unwrap().is_empty() && store.copies.lock().unwrap().is_empty(), "a refused key reads and writes nothing at all");
}
