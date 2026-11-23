//! A pull: a job that copies the objects of a remote S3 endpoint into a bucket of this cluster.
use crate::common::{Env, Plan, entry_of, report, run, run_as, version};
use s3lite_batch::batch_authz::new_batch_job_submitter_with;
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateResourceType, BatchReplicateFilter,
};
use s3lite_batch::batch_retry::is_batch_job_unavailable;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{AuthCtx, BucketMetadataRegistry};
use s3lite_types::cmd::env;
use s3lite_types::domain::types::batch_job_common_types::BatchJobKV;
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
use crate::memory_s3::{FailRule, ObjectSpec};

const REMOTE_TYPE: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_REMOTE;
const S3: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_S3;

async fn versioned_pair(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", true, false).await;
    env.remote.make_bucket("src", true);
    env
}

async fn plain_pair(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", false, false).await;
    env.remote.make_bucket("src", false);
    env
}

fn filter_of(configure: impl FnOnce(&mut BatchReplicateFilter)) -> BatchReplicateFilter {
    let mut filter = BatchReplicateFilter::default();
    configure(&mut filter);
    filter
}

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.into(), value: value.into(), ..Default::default() }
}

async fn exists(env: &Env, key: &str) -> bool {
    env.local_info("dest", key).await.is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_from_a_cluster_copies_every_version_with_its_id_and_metadata() {
    let env = versioned_pair("pull-versions").await;
    env.remote.put("src", "a", ObjectSpec::new(b"one").version(&version(1)).header("x-amz-meta-color", "blue").content_type("text/plain").modified(1_700_000_001));
    env.remote.put("src", "a", ObjectSpec::new(b"two!").version(&version(2)).modified(1_700_000_002));
    env.remote.put("src", "dir/b", ObjectSpec::new(b"bee").version(&version(3)));

    run(&env, "pull-versions", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();

    let outcome = report(&env, "pull-versions");
    assert_eq!((outcome.objects, outcome.objects_failed), (3, 0), "{outcome:?}");
    assert!(outcome.complete && !outcome.failed, "{outcome:?}");
    assert_eq!(outcome.bucket, "dest");
    let latest = env.local_info("dest", "a").await.unwrap();
    assert_eq!((latest.size, latest.version_id.as_str()), (4, version(2).as_str()));
    let first = env.local_version("dest", "a", &version(1)).await.unwrap();
    assert_eq!(first.size, 3);
    assert_eq!(entry_of(&first, "x-amz-meta-color").as_deref(), Some("blue"));
    assert_eq!(env.local_body("dest", "a").await, b"two!");
    assert_eq!(env.local_body("dest", "dir/b").await, b"bee");

    let reads = env.remote.requests_of("GET", "src/a");
    assert!(reads.iter().all(|read| read.has_query("versionId") && read.header("if-match").is_some()), "a read names the version and its ETag");

    // a finished job is not run again
    let before = env.remote.requests().len();
    run(&env, "pull-versions", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    assert_eq!(env.remote.requests().len(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_goes_through_the_prefixes_and_writes_under_the_target_prefix() {
    let env = versioned_pair("pull-prefixes").await;
    for (key, number) in [("dir/b", 1), ("other/c", 2), ("a", 3)] {
        env.remote.put("src", key, ObjectSpec::new(key.as_bytes()).version(&version(number)));
    }
    let plan = Plan::pull(REMOTE_TYPE, "src", "dest").prefixes(&["dir/", "other/"]).target_prefix("copy");
    run(&env, "pull-prefixes", &plan).await.unwrap();
    assert!(exists(&env, "copy/dir/b").await && exists(&env, "copy/other/c").await);
    assert!(!exists(&env, "copy/a").await && !exists(&env, "a").await);
    assert_eq!(report(&env, "pull-prefixes").objects, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_keeps_the_delete_markers_of_a_cluster_as_delete_markers() {
    let env = versioned_pair("pull-markers").await;
    env.remote.put("src", "gone", ObjectSpec::new(b"was here").version(&version(1)).modified(1_700_000_001));
    env.remote.put("src", "gone", ObjectSpec::delete_marker().version(&version(2)).modified(1_700_000_002));
    run(&env, "pull-markers", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-markers");
    assert_eq!((outcome.objects, outcome.delete_markers), (1, 1), "{outcome:?}");
    assert!(env.local_info("dest", "gone").await.is_err(), "the newest version is a marker");
    assert_eq!(env.local_version("dest", "gone", &version(1)).await.unwrap().size, 8);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_from_an_s3_service_takes_the_latest_objects_without_their_version_ids() {
    let env = plain_pair("pull-s3").await;
    env.remote.put("src", "a", ObjectSpec::new(b"alpha"));
    env.remote.put("src", "b/c", ObjectSpec::new(b"gamma").header("x-amz-meta-origin", "paris"));
    run(&env, "pull-s3", &Plan::pull(S3, "src", "dest")).await.unwrap();
    assert!(report(&env, "pull-s3").complete);
    assert_eq!(env.local_body("dest", "a").await, b"alpha");
    let copied = env.local_info("dest", "b/c").await.unwrap();
    assert_eq!(entry_of(&copied, "x-amz-meta-origin").as_deref(), Some("paris"));
    assert!(env.remote.requests_of("GET", "src/a").iter().all(|read| !read.has_query("versionId")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tag_filter_of_a_pull_reads_the_tags_of_each_object_and_takes_those_that_match() {
    let env = plain_pair("pull-filter-tags").await;
    env.remote.put("src", "blue", ObjectSpec::new(b"1").tags("team=blue"));
    env.remote.put("src", "red", ObjectSpec::new(b"2").tags("team=red"));
    env.remote.put("src", "untagged", ObjectSpec::new(b"3"));
    let plan = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.tags = vec![pair("team", "blue")]));
    run(&env, "pull-filter-tags", &plan).await.unwrap();
    assert!(exists(&env, "blue").await);
    assert!(!exists(&env, "red").await && !exists(&env, "untagged").await);
    assert_eq!(report(&env, "pull-filter-tags").objects, 1);
    assert_eq!(env.remote.requests_of("GET", "src/blue").iter().filter(|read| read.has_query("tagging")).count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_filter_of_a_pull_reads_the_metadata_of_each_object() {
    let env = plain_pair("pull-filter-meta").await;
    env.remote.put("src", "paris", ObjectSpec::new(b"1").header("x-amz-meta-origin", "paris"));
    env.remote.put("src", "rome", ObjectSpec::new(b"2").header("x-amz-meta-origin", "rome"));
    let plan = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.metadata = vec![pair("x-amz-meta-origin", "par*")]));
    run(&env, "pull-filter-meta", &plan).await.unwrap();
    assert!(exists(&env, "paris").await && !exists(&env, "rome").await);
    assert!(!env.remote.requests_of("HEAD", "src/").is_empty(), "the listing does not carry user metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_storage_class_filter_is_decided_by_the_listing_alone() {
    let env = plain_pair("pull-filter-class").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    let standard = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.metadata = vec![pair("X-Amz-Storage-Class", "STANDARD")]));
    run(&env, "pull-class-standard", &standard).await.unwrap();
    assert!(exists(&env, "a").await);
    assert!(env.remote.requests_of("HEAD", "src/").is_empty(), "no stat of the object");

    let other_env = plain_pair("pull-filter-class-other").await;
    other_env.remote.put("src", "a", ObjectSpec::new(b"1"));
    let glacier = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.metadata = vec![pair("X-Amz-Storage-Class", "GLACIER")]));
    run(&other_env, "pull-class-glacier", &glacier).await.unwrap();
    assert!(!exists(&other_env, "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_age_and_the_dates_of_the_filter_bound_a_pull() {
    let env = plain_pair("pull-filter-age").await;
    env.remote.put("src", "old", ObjectSpec::new(b"1").modified(1_000_000_000));
    env.remote.put("src", "newer", ObjectSpec::new(b"2").modified(1_800_000_000));
    let plan = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.created_before = s3lite_time::Timestamp::from_unix(1_500_000_000, 0).unwrap()));
    run(&env, "pull-filter-age", &plan).await.unwrap();
    assert!(exists(&env, "old").await && !exists(&env, "newer").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_cannot_be_looked_at_is_left_out_without_failing_the_job() {
    let env = plain_pair("pull-filter-gone").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1").header("x-amz-meta-origin", "paris"));
    env.remote.put("src", "b", ObjectSpec::new(b"2").header("x-amz-meta-origin", "paris"));
    env.remote.fail(FailRule::new("HEAD", "src/a", 404, "NoSuchKey"));
    env.remote.fail(FailRule::new("HEAD", "src/b", 500, "InternalError"));
    let plan = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.metadata = vec![pair("x-amz-meta-origin", "paris")]));
    run(&env, "pull-filter-fails", &plan).await.unwrap();
    let outcome = report(&env, "pull-filter-fails");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 0));
    assert!(outcome.complete);

    let tagged = plain_pair("pull-filter-tag-fails").await;
    tagged.remote.put("src", "a", ObjectSpec::new(b"1").tags("a=b"));
    tagged.remote.fail(FailRule::new("GET", "src/a", 404, "NoSuchKey").with_query("tagging"));
    let plan = Plan::pull(S3, "src", "dest").filter(filter_of(|filter| filter.tags = vec![pair("a", "b")]));
    run(&tagged, "pull-tag-fails", &plan).await.unwrap();
    assert!(!exists(&tagged, "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_object_is_pulled_part_by_part() {
    let env = versioned_pair("pull-multipart").await;
    let first = vec![b'x'; 5 << 20];
    env.remote.put("src", "big", ObjectSpec::multipart(&[&first, b"tail"]).version(&version(1)));
    run(&env, "pull-multipart", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    assert!(report(&env, "pull-multipart").complete);
    let copied = env.local_info("dest", "big").await.unwrap();
    assert_eq!(copied.size, (5 << 20) + 4);
    assert!(copied.e_tag.ends_with("-2"));
    let parts: Vec<String> = env.remote.requests_of("GET", "src/big").iter().filter_map(|read| read.query_value("partNumber").map(str::to_string)).collect();
    assert_eq!(parts, vec!["1".to_string(), "2".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_pull_that_fails_in_a_part_leaves_nothing_behind() {
    let env = versioned_pair("pull-multipart-fail").await;
    let first = vec![b'x'; 5 << 20];
    env.remote.put("src", "big", ObjectSpec::multipart(&[&first, b"tail"]).version(&version(1)));
    env.remote.fail(FailRule::new("GET", "src/big", 500, "InternalError").with_query_value("partNumber", "2"));
    run(&env, "pull-multipart-fail", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-multipart-fail");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
    assert!(outcome.failed && !outcome.complete);
    assert!(!exists(&env, "big").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_etag_that_is_not_a_part_count_fails_the_object_and_one_with_more_dashes_is_a_plain_object() {
    let env = plain_pair("pull-etags").await;
    env.remote.put("src", "bad", ObjectSpec::new(b"1").etag("abc-notanumber"));
    env.remote.put("src", "dashed", ObjectSpec::new(b"22").etag("a-b-c"));
    run(&env, "pull-etags", &Plan::pull(S3, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-etags");
    assert_eq!((outcome.objects, outcome.objects_failed), (1, 1), "{outcome:?}");
    assert!(exists(&env, "dashed").await && !exists(&env, "bad").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_is_gone_when_it_is_read_is_not_counted() {
    let env = plain_pair("pull-gone").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    env.remote.fail(FailRule::new("GET", "src/a", 404, "NoSuchKey"));
    run(&env, "pull-gone", &Plan::pull(S3, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-gone");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 0));
    assert!(outcome.complete);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_that_fails_counts_the_object_as_failed_and_the_job_tries_again() {
    let env = plain_pair("pull-fails").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    env.remote.put("src", "b", ObjectSpec::new(b"2"));
    env.remote.fail(FailRule::new("GET", "src/a", 500, "InternalError"));
    run(&env, "pull-fails", &Plan::pull(S3, "src", "dest").attempts(2)).await.unwrap();
    let outcome = report(&env, "pull-fails");
    assert_eq!((outcome.objects, outcome.objects_failed), (1, 1), "{outcome:?}");
    assert!(outcome.failed && !outcome.complete);
    assert_eq!(env.remote.requests_of("GET", "src/a").iter().filter(|read| !read.has_query("tagging")).count(), 2, "one read per attempt");
    assert!(exists(&env, "b").await);

    // a read of an object that changed since it was listed does not hold either
    let changed = plain_pair("pull-changed").await;
    changed.remote.put("src", "a", ObjectSpec::new(b"1"));
    changed.remote.fail(FailRule::new("GET", "src/a", 412, "PreconditionFailed"));
    run(&changed, "pull-changed", &Plan::pull(S3, "src", "dest")).await.unwrap();
    assert_eq!(report(&changed, "pull-changed").objects_failed, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_is_denied_refuses_the_job() {
    let env = plain_pair("pull-denied").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    env.remote.fail(FailRule::new("GET", "src", 403, "AccessDenied").with_query("list-type"));
    run(&env, "pull-denied", &Plan::pull(S3, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-denied");
    assert!(outcome.failed && !outcome.complete, "{outcome:?}");
    assert!(outcome.failure_reason.contains("source listing denied"), "{outcome:?}");
    assert!(!exists(&env, "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_fails_pauses_the_job_and_a_missing_remote_bucket_ends_it_with_the_error() {
    let env = versioned_pair("pull-listing-fails").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1").version(&version(1)));
    env.remote.fail(FailRule::new("GET", "src", 500, "InternalError").with_query("versions"));
    let paused = run(&env, "pull-listing-fails", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap_err();
    assert!(is_batch_job_unavailable(&paused), "{paused}");

    let missing = versioned_pair("pull-no-bucket").await;
    let ended = run(&missing, "pull-no-bucket", &Plan::pull(REMOTE_TYPE, "elsewhere", "dest")).await;
    assert!(ended.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_that_may_not_write_the_target_refuses_the_job() {
    let env = plain_pair("pull-refused").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    let nobody = env.server.add_user("nobody", "nobodysecret12345", None).await;
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &nobody).unwrap();
    run_as(&env, "pull-refused", &Plan::pull(S3, "src", "dest"), submitter).await.unwrap();
    let outcome = report(&env, "pull-refused");
    assert!(outcome.failed, "{outcome:?}");
    assert!(!outcome.failure_reason.is_empty(), "{outcome:?}");
    assert!(!exists(&env, "a").await);

    // a stored job whose submitter is gone is refused once and stays refused
    let again = run_as(&env, "pull-refused", &Plan::pull(S3, "src", "dest"), env.root_submitter()).await;
    assert!(again.is_ok());
    assert!(report(&env, "pull-refused").failed);
}
