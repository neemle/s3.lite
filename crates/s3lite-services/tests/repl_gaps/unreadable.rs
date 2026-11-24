//! What the replication does with a bucket the configuration of which cannot be read, with a version the source cannot size, and with a
//! null version a resync leaves alone.
use crate::object_run::{DATA, count, replicated_object, run, task_of};
use crate::prelude::*;
use crate::remote_s3::RemoteVersion;
use crate::replication::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::collections::HashMap;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_the_configuration_of_which_cannot_be_read_is_reported_by_every_call_that_needs_it() {
    let replication = Replication::start("unreadable-config").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let faulty = FaultyObjects::install(app);
    faulty.fail("get_object_n_info");

    assert!(configured_replication(&app.buckets, &ctx, "never-loaded").await.is_none());
    assert!(get_proxy_targets(app, &ctx, "never-loaded", "obj", &ObjectOptions::default()).await.targets.is_empty());
    let mut object = task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE);
    object.bucket = "never-loaded".to_string();
    assert!(replicate_object(app, &ctx, object, faulty.clone()).await.targets.is_empty());
    let deletion = DeletedObjectReplicationInfo { bucket: "never-loaded".to_string(), deleted_object: DeletedObject { object_name: "obj".to_string(), delete_marker: true, ..Default::default() }, ..Default::default() };
    assert!(replicate_delete(app, &ctx, deletion, faulty.clone()).await.targets.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_is_gone_is_not_healed_and_one_without_a_size_is_reported() {
    let replication = Replication::start("unreadable-size").await;
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let mut gone = task_of(&stored, bucket_replication::HEAL_REPLICATION_TYPE);
    gone.version_id = "00000000-0000-4000-8000-0000000000ff".to_string();
    assert_eq!(run(&replication, gone).await.targets[0].replication_status, *bucket_replication::FAILED);

    // a version sealed for the server, the stored size of which is not the size of a sealed one
    let options = ObjectOptions { user_defined: HashMap::from([(s3lite_services::internal::crypto::META_ALGORITHM.to_string(), "DAREv2-HMAC-SHA256".to_string())]), ..Default::default() };
    let sealed = replication.server.put_object_with(SOURCE, "sealed", DATA, options).await.expect("the version is stored as it is");
    for op_type in [bucket_replication::OBJECT_REPLICATION_TYPE, bucket_replication::HEAL_REPLICATION_TYPE] {
        let infos = run(&replication, task_of(&sealed, op_type)).await;
        assert_eq!(infos.targets[0].replication_status, *bucket_replication::FAILED, "{op_type:?}");
    }
    assert!(replication.remote.latest("sealed").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_null_version_that_is_newer_than_the_replica_is_left_alone_by_a_resync() {
    let (replication, stored) = replicated_object("unreadable-null").await;
    let app = replication.server.app;
    replication.remote.state.lock().versions.insert("obj".to_string(), vec![RemoteVersion { version_id: "null".to_string(), data: DATA.to_vec(), ..Default::default() }]);
    let source = ObjectInfo { version_id: "null".to_string(), mod_time: s3lite_time::Timestamp::now(), ..stored.clone() };
    let mut info = task_of(&source, bucket_replication::EXISTING_OBJECT_REPLICATION_TYPE);
    info.version_id = "null".to_string();
    let client = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let ctx = Ctx::background();
    let puts = count(&replication, "PUT");
    let outcome = TargetComparison::new(app, &ctx, &info, &client, &source).decide().await;
    assert!(matches!(outcome, HeadOutcome::InSync { recorded: true }));
    assert_eq!(count(&replication, "PUT"), puts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_version_the_target_cannot_compare_is_sent_whole() {
    let replication = Replication::start("unreadable-sealed").await;
    let app = replication.server.app;
    let options = ObjectOptions {
        user_defined: HashMap::from([
            (s3lite_services::internal::crypto::META_SEALED_KEY_SSEC.to_string(), "c2VhbGVk".to_string()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), DATA.len().to_string()),
        ]),
        ..Default::default()
    };
    let sealed = replication.server.put_object_with(SOURCE, "sealed", DATA, options).await.expect("the version is stored as it is");
    // the target refuses the head of a sealed object with the answer of an object that was stored with a key
    let description: &'static str = Box::leak(ERROR_CODES.to_api_err(ERR_SSE_ENCRYPTED_OBJECT).description.clone().into_boxed_str());
    replication.remote.fail_always_saying("HEAD", "/dst/sealed", 400, "InvalidRequest", description);
    let infos = run(&replication, task_of(&sealed, bucket_replication::HEAL_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets.len(), 1);

    // asked straight, the comparison tells that the whole version is to be sent
    let info = task_of(&sealed, bucket_replication::HEAL_REPLICATION_TYPE);
    let client = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let source = ObjectInfo { user_defined: HashMap::from([(s3lite_services::internal::crypto::META_SEALED_KEY_SSEC.to_string(), "c2VhbGVk".to_string())]), ..sealed };
    let ctx = Ctx::background();
    assert!(matches!(TargetComparison::new(app, &ctx, &info, &client, &source).decide().await, HeadOutcome::Apply(action) if action == REPLICATE_ALL));
    // another refusal of the head of a sealed version is the refusal of any other
    replication.remote.clear_failures();
    replication.remote.fail_always_saying("HEAD", "/dst/sealed", 403, "AccessDenied", "access denied");
    assert!(matches!(TargetComparison::new(app, &ctx, &info, &client, &source).decide().await, HeadOutcome::Rejected(_)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_version_for_a_throttled_target_is_sent_without_a_deadline() {
    let replication = Replication::start("unreadable-large").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let size = MIN_LARGE_OBJ_SIZE + 1;
    let zeros = Box::new(s3lite_services::internal::hash::PlainReader(Box::new(std::io::Read::take(std::io::repeat(0), size as u64))));
    let reader = s3lite_services::internal::hash::new_reader(&ctx, zeros, s3lite_services::internal::hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    let large = ObjectLayer::put_object(&*replication.server.objects(), &ctx, ObjectRef::new(SOURCE, "large"), new_put_obj_reader(std::sync::Arc::new(reader)), ObjectOptions::default()).await.expect("the large version");
    app.repl.bucket_monitor.set_bandwidth_limit(SOURCE, &replication.arn, 1 << 40);
    let infos = run(&replication, task_of(&large, bucket_replication::OBJECT_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets.len(), 1);
    assert_eq!(infos.targets[0].size, size);
}
