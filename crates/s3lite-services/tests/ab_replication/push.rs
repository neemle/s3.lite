//! A push: a job that copies the objects of a bucket of this cluster to a remote S3 endpoint.
use crate::common::{Env, Plan, report, run, run_as};
use s3lite_batch::batch_authz::new_batch_job_submitter_with;
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateResourceType, BatchReplicateFilter,
};
use s3lite_pools::{ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{AuthCtx, ObjectDeleter, document, done};
use s3lite_types::cmd::{CompletePart, ObjectInfo, env};
use s3lite_types::domain::types::batch_job_common_types::BatchJobKV;
use s3lite_types::reloc::readers::new_put_obj_reader;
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
use s3lite_ctx::Ctx;
use s3lite_services::internal::hash;
use crate::memory_s3::{FailRule, ObjectSpec};
use std::collections::HashMap;
use std::sync::Arc;

const REMOTE_TYPE: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_REMOTE;
const S3: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_S3;

async fn pair(tag: &str, versioned: bool) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("local", versioned, false).await;
    env.remote.make_bucket("remote", versioned);
    env
}

fn filter_of(configure: impl FnOnce(&mut BatchReplicateFilter)) -> BatchReplicateFilter {
    let mut filter = BatchReplicateFilter::default();
    configure(&mut filter);
    filter
}

fn pair_of(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.into(), value: value.into(), ..Default::default() }
}

fn defined(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

async fn store(env: &Env, key: &str, data: &[u8], user_defined: HashMap<String, String>, versioned: bool) -> ObjectInfo {
    env.server.put_object_with("local", key, data, ObjectOptions { user_defined, versioned, ..Default::default() }).await
}

/// A multipart object of this cluster: the parts are uploaded as they are.
async fn store_multipart(env: &Env, key: &str, parts: &[Vec<u8>]) -> ObjectInfo {
    let ctx = Ctx::background();
    let objects = env.server.objects();
    let upload = objects.new_multipart_upload(&ctx, "local", key, ObjectOptions::default()).await.expect("upload");
    let mut completed = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let size = part.len() as i64;
        let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(part.clone()))));
        let reader = hash::new_reader(&ctx, source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
        let part_ref = PartRef { upload: UploadRef::new("local", key, &upload.upload_id), part_id: index as i32 + 1 };
        let stored = objects.put_object_part(&ctx, part_ref, new_put_obj_reader(Arc::new(reader)), ObjectOptions::default()).await.expect("part");
        completed.push(CompletePart { part_number: stored.part_number, e_tag: stored.e_tag.clone(), ..Default::default() });
    }
    objects.complete_multipart_upload(&ctx, UploadRef::new("local", key, &upload.upload_id), completed, ObjectOptions::default()).await.expect("complete")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_copies_the_objects_with_their_data_and_metadata() {
    let env = pair("push-copy", false).await;
    store(&env, "a", b"hello", defined(&[("x-amz-meta-color", "blue"), ("content-type", "text/plain")]), false).await;
    store(&env, "dir/b", b"bee", HashMap::new(), false).await;
    run(&env, "push-copy", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();

    let outcome = report(&env, "push-copy");
    assert_eq!((outcome.objects, outcome.objects_failed), (2, 0), "{outcome:?}");
    assert!(outcome.complete && !outcome.failed);
    assert_eq!(outcome.bucket, "local");
    let copied = env.remote.latest("remote", "a").expect("copied");
    assert_eq!(copied.data(), b"hello");
    assert!(copied.headers.iter().any(|(name, value)| name == "x-amz-meta-color" && value == "blue"), "{:?}", copied.headers);
    assert_eq!(env.remote.latest("remote", "dir/b").unwrap().data(), b"bee");
    let puts = env.remote.requests_of("PUT", "remote/a");
    assert!(puts[0].headers.iter().any(|(name, _)| name.starts_with("x-minio-source")), "the copy says where it comes from: {:?}", puts[0].headers);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_goes_through_the_prefixes_and_writes_under_the_target_prefix() {
    let env = pair("push-prefixes", false).await;
    for key in ["dir/b", "other/c", "a"] {
        store(&env, key, key.as_bytes(), HashMap::new(), false).await;
    }
    let plan = Plan::push(REMOTE_TYPE, "local", "remote").prefixes(&["dir/", "other/"]).target_prefix("mirror");
    run(&env, "push-prefixes", &plan).await.unwrap();
    assert_eq!(env.remote.keys("remote"), vec!["mirror/dir/b".to_string(), "mirror/other/c".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_to_a_cluster_sends_every_version_and_a_push_to_an_s3_service_the_latest_only() {
    let env = pair("push-versions-cluster", true).await;
    let first = store(&env, "a", b"one", HashMap::new(), true).await;
    let second = store(&env, "a", b"two", HashMap::new(), true).await;
    run(&env, "push-versions-cluster", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();
    assert_eq!(report(&env, "push-versions-cluster").objects, 2);
    let versions = env.remote.versions("remote", "a");
    assert_eq!(versions.len(), 2, "both versions arrived");
    assert_ne!(first.version_id, second.version_id);

    let s3 = pair("push-versions-s3", true).await;
    store(&s3, "a", b"one", HashMap::new(), true).await;
    store(&s3, "a", b"two", HashMap::new(), true).await;
    run(&s3, "push-versions-s3", &Plan::push(S3, "local", "remote")).await.unwrap();
    assert_eq!(report(&s3, "push-versions-s3").objects, 1);
    assert_eq!(s3.remote.latest("remote", "a").unwrap().data(), b"two");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_is_sent_to_a_cluster_as_a_delete_marker_and_skipped_for_an_s3_service() {
    let env = pair("push-markers", true).await;
    store(&env, "gone", b"was here", HashMap::new(), true).await;
    let marker = ObjectLayer::delete_object(&*env.server.objects(), &Ctx::background(), "local", "gone", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    store(&env, "kept", b"stays", HashMap::new(), true).await;
    run(&env, "push-markers", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();
    let outcome = report(&env, "push-markers");
    assert_eq!((outcome.objects, outcome.delete_markers), (2, 1), "{outcome:?}");
    let deletes = env.remote.requests_of("DELETE", "remote/gone");
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].query_value("versionId"), Some(marker.version_id.as_str()));
    assert_eq!(deletes[0].header("x-minio-source-deletemarker"), Some("true"));

    let s3 = pair("push-markers-s3", true).await;
    store(&s3, "gone", b"was here", HashMap::new(), true).await;
    ObjectLayer::delete_object(&*s3.server.objects(), &Ctx::background(), "local", "gone", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    store(&s3, "kept", b"stays", HashMap::new(), true).await;
    run(&s3, "push-markers-s3", &Plan::push(S3, "local", "remote")).await.unwrap();
    assert!(s3.remote.requests_of("DELETE", "remote/gone").is_empty(), "a marker and the versions under it are not sent to an S3 service");
    assert_eq!(s3.remote.keys("remote"), vec!["kept".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_filters_of_a_push_are_applied_while_the_bucket_is_walked() {
    let env = pair("push-filters", false).await;
    let tagged = defined(&[(s3lite_services::internal::http::AMZ_OBJECT_TAGGING, "team=blue")]);
    store(&env, "blue", b"1", tagged, false).await;
    store(&env, "red", b"2", defined(&[(s3lite_services::internal::http::AMZ_OBJECT_TAGGING, "team=red")]), false).await;
    store(&env, "paris", b"3", defined(&[("x-amz-meta-origin", "paris")]), false).await;
    let by_tag = Plan::push(REMOTE_TYPE, "local", "remote").filter(filter_of(|filter| filter.tags = vec![pair_of("team", "blue")]));
    run(&env, "push-filter-tags", &by_tag).await.unwrap();
    assert_eq!(env.remote.keys("remote"), vec!["blue".to_string()]);

    let by_metadata = Plan::push(REMOTE_TYPE, "local", "remote").filter(filter_of(|filter| filter.metadata = vec![pair_of("x-amz-meta-origin", "par*")]));
    run(&env, "push-filter-meta", &by_metadata).await.unwrap();
    assert!(env.remote.keys("remote").contains(&"paris".to_string()));
    assert!(!env.remote.keys("remote").contains(&"red".to_string()));

    let too_old = Plan::push(REMOTE_TYPE, "local", "remote").filter(filter_of(|filter| filter.older_than = s3lite_services::pkg::xtime::Duration(std::time::Duration::from_secs(3600 * 24 * 365 * 100))));
    let before = env.remote.requests_of("PUT", "remote/").len();
    run(&env, "push-filter-age", &too_old).await.unwrap();
    assert_eq!(env.remote.requests_of("PUT", "remote/").len(), before, "nothing is that old");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_object_is_pushed_as_a_multipart_upload() {
    let env = pair("push-multipart", false).await;
    let first = vec![b'x'; 5 << 20];
    store_multipart(&env, "big", &[first.clone(), b"tail".to_vec()]).await;
    run(&env, "push-multipart", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();
    assert!(report(&env, "push-multipart").complete);
    let copied = env.remote.latest("remote", "big").unwrap();
    assert_eq!(copied.data().len(), (5 << 20) + 4);
    assert!(copied.parts.len() >= 2, "the object arrived in parts");
    assert!(!env.remote.requests_of("POST", "remote/big").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_push_that_fails_in_a_part_aborts_the_upload() {
    let env = pair("push-multipart-fail", false).await;
    store_multipart(&env, "big", &[vec![b'x'; 5 << 20], b"tail".to_vec()]).await;
    env.remote.fail(FailRule::new("PUT", "remote/big", 500, "InternalError").with_query_value("partNumber", "2"));
    run(&env, "push-multipart-fail", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();
    let outcome = report(&env, "push-multipart-fail");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
    assert!(env.remote.latest("remote", "big").is_none());
    assert_eq!(env.remote.aborted_uploads().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_copy_is_retried_and_what_the_target_has_is_not_copied_again() {
    let env = pair("push-retry", false).await;
    let done = store(&env, "done", b"already there", HashMap::new(), false).await;
    store(&env, "flaky", b"second try", HashMap::new(), false).await;
    env.remote.put("remote", "done", ObjectSpec::new(b"already there").etag(&done.e_tag));
    env.remote.fail(FailRule::new("PUT", "remote/flaky", 500, "InternalError").times(1));
    run(&env, "push-retry", &Plan::push(REMOTE_TYPE, "local", "remote").attempts(2)).await.unwrap();
    let outcome = report(&env, "push-retry");
    assert!(outcome.complete && !outcome.failed, "{outcome:?}");
    assert_eq!(outcome.objects, 2);
    assert_eq!(env.remote.requests_of("PUT", "remote/done").len(), 1, "the second attempt finds it there");
    assert_eq!(env.remote.requests_of("PUT", "remote/flaky").len(), 2);
    assert_eq!(env.remote.latest("remote", "flaky").unwrap().data(), b"second try");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_the_target_may_not_stat_is_not_retried() {
    let env = pair("push-retry-delete", true).await;
    store(&env, "gone", b"was here", HashMap::new(), true).await;
    ObjectLayer::delete_object(&*env.server.objects(), &Ctx::background(), "local", "gone", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    env.remote.fail(FailRule::new("DELETE", "remote/gone", 500, "InternalError").times(1));
    env.remote.fail(FailRule::new("HEAD", "remote/gone", 405, "MethodNotAllowed"));
    run(&env, "push-retry-delete", &Plan::push(REMOTE_TYPE, "local", "remote").attempts(2)).await.unwrap();
    let log: Vec<String> = env.remote.requests().iter().map(|request| format!("{} {} {:?}", request.method, request.path, request.query)).collect();
    assert_eq!(env.remote.requests_of("DELETE", "remote/gone").len(), 1, "the retry only stats: {log:?}");
    assert_eq!(env.remote.requests_of("HEAD", "remote/gone").len(), 2, "the retry stats the marker and the version under it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_the_target_refuses_is_a_failure_and_one_that_is_there_already_is_not() {
    let env = pair("push-errors", false).await;
    store(&env, "refused", b"1", HashMap::new(), false).await;
    store(&env, "present", b"2", HashMap::new(), false).await;
    env.remote.fail(FailRule::new("PUT", "remote/refused", 500, "InternalError"));
    env.remote.fail(FailRule::new("PUT", "remote/present", 412, "PreconditionFailed"));
    run(&env, "push-errors", &Plan::push(REMOTE_TYPE, "local", "remote")).await.unwrap();
    let outcome = report(&env, "push-errors");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
    assert!(outcome.failed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_cannot_be_walked_ends_the_job_with_the_error() {
    let env = pair("push-no-bucket", false).await;
    let ended = run(&env, "push-no-bucket", &Plan::push(REMOTE_TYPE, "elsewhere", "remote")).await;
    assert!(ended.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_that_may_not_read_the_source_refuses_the_job() {
    let env = pair("push-refused", false).await;
    store(&env, "a", b"1", HashMap::new(), false).await;
    let nobody = env.server.add_user("nobody", "nobodysecret12345", None).await;
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &nobody).unwrap();
    run_as(&env, "push-refused", &Plan::push(REMOTE_TYPE, "local", "remote"), submitter).await.unwrap();
    let outcome = report(&env, "push-refused");
    assert!(outcome.failed, "{outcome:?}");
    assert!(!outcome.failure_reason.is_empty());
    assert!(env.remote.keys("remote").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_that_may_read_and_list_can_submit_a_push() {
    let env = pair("push-user", false).await;
    store(&env, "a", b"1", HashMap::new(), false).await;
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:ListBucket", "s3:ListBucketVersions", "s3:GetObject", "s3:GetObjectVersion"], "Resource": ["arn:aws:s3:::*"]},
    ]})
    .to_string();
    let reader = env.server.add_user("reader", "readersecret12345", Some(&document)).await;
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &reader).unwrap();
    run_as(&env, "push-user", &Plan::push(REMOTE_TYPE, "local", "remote"), submitter).await.unwrap();
    assert!(report(&env, "push-user").complete);
    assert_eq!(env.remote.keys("remote"), vec!["a".to_string()]);
}
