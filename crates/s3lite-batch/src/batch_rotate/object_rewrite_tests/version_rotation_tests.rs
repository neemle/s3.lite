use super::*;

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

#[tokio::test]
async fn a_copy_in_a_pool_is_read_and_rewritten_in_that_same_pool() {
    let body = b"rotate me in a pool";
    let pools = pool_layer(body, false);
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

    rewrite.rewrite(&submitter, "a.jpg", current, 2).await.expect("the copy of pool 2 is rewritten in pool 2");

    let opened = pools.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1, "the payload of a legacy copy is opened from the pool that holds it");
    assert_eq!((opened[0].0, opened[0].1.as_str(), opened[0].2.as_str()), (2, "photos", "a.jpg"), "the pool named by the read is the pool that is opened, not the one the key routes to");
    assert_eq!(opened[0].3.version_id, "v-1", "the copy is addressed by the version that was listed");
    assert!(opened[0].3.no_audit_log, "a rotation reads a copy without writing an audit entry for it");
    let reads = store.reads.lock().unwrap().clone();
    assert!(reads.is_empty(), "the object layer is not asked for the payload of a pooled copy: {reads:?}");

    let written = pools.rewritten.lock().unwrap().clone();
    assert_eq!(written.len(), 1, "the rewrite is handed to the pool layer once");
    assert_eq!((written[0].0, written[0].1.as_str(), written[0].2.as_str()), (2, "photos", "a.jpg"), "the rewrite stays in the pool whose copy was read");
    assert!(written[0].3.key_rotation, "the pool is told this is the rotation of a key, not a new object");
    assert!(!written[0].3.metadata_only, "the payload of a legacy copy was encrypted again");
    assert!(written[0].3.put_obj_reader.is_some(), "the re-encrypted payload travels with the rewrite");
    assert_eq!(written[0].4.version_id, "v-1", "the source of the rewrite is the version that was read");
    assert_eq!(written[0].5.version_id, "v-1", "the rewrite keeps that version id");
    let copies = store.copies.lock().unwrap().clone();
    assert!(copies.is_empty(), "a pooled copy is never rewritten through the object layer: {} copies", copies.len());
}

#[tokio::test]
async fn a_pool_that_started_moving_after_the_read_is_left_to_a_later_run() {
    let body = b"rotate me";
    let pools = pool_layer(body, true);
    let app = app_with_pools(&pools);
    let store = Arc::new(BatchObjects::default());
    let rotate = rotation();
    let ctx = Ctx::background();
    let submitter = submitter_of(app);
    let rewrite = ObjectRewrite { rotate: &rotate, ctx: &ctx, api: &*store, app, sse_kms: false, versioned: true, version_suspended: false };
    let current = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), legacy: true, ..Default::default() };

    let error = rewrite.rewrite(&submitter, "a.jpg", current, 2).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ERR_BATCH_ROTATE_MOVING), "the pool state is checked again right before the write: {error}");
    assert_eq!(pools.opened.lock().unwrap().len(), 1, "the copy was opened before the pool was found to be moving");
    assert!(pools.rewritten.lock().unwrap().is_empty(), "nothing is written into a pool that is being moved");
    assert!(store.copies.lock().unwrap().is_empty(), "and nothing is written anywhere else either");
}
