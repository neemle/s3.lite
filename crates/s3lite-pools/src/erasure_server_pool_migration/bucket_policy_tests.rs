//! The configuration of a bucket a walk of a pool that is being emptied reads before it moves the first version, and the
//! lifecycle decision it makes for each version with it.
use super::bucket_policy::BucketPolicy;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

const STAMP: i64 = 1_700_000_500;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

/// The bucket of the fixture with what the test names of its configuration.
fn bucket_with(pools: &ErasureServerPools, rules: Option<&str>, versioned: bool, replicated: bool) {
    let lifecycle_config = rules.map(|elements| {
        let xml = format!("<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status>{elements}</Rule></LifecycleConfiguration>");
        Arc::new(lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts"))
    });
    let replication_config = replicated.then(|| {
        Arc::new(replication::parse_config(&mut std::io::Cursor::new(
            "<ReplicationConfiguration><Role>arn:aws:s3:::archive</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination></Rule></ReplicationConfiguration>",
        ))
        .expect("a replication document the S3 layer accepts"))
    });
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created: at(1_700_000_000),
            lifecycle_config,
            lifecycle_config_updated_at: at(STAMP),
            versioning_config: versioned.then(|| Arc::new(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() })),
            replication_config,
            ..Default::default()
        },
    );
}

fn version_of(name: &str, written: Timestamp) -> FileInfo {
    FileInfo { name: name.into(), mod_time: written, size: 5, is_latest: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_the_bucket_that_holds_the_metadata_of_the_system_is_empty() {
    let (pools, _) = writable_pools(1, 4);
    let meta = pools.sys().meta().to_string();

    let policy = BucketPolicy::load(&pools, &Ctx::background(), &meta).await.expect("the meta bucket has no configuration to read");

    assert!(policy.versioning.is_none() && policy.lifecycle.is_none(), "nothing the walk could evaluate");
    assert!(policy.lifecycle_updated_at.is_zero());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_carries_its_versioning_and_the_lifecycle_with_the_moment_it_was_set() {
    let (pools, _) = writable_pools(1, 4);
    bucket_with(&pools, Some("<Expiration><Days>1</Days></Expiration>"), true, true);

    let policy = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.expect("a bucket with a configuration");

    assert!(policy.versioning.as_ref().is_some_and(|versioning| versioning.versioned("any")), "the bucket is versioned");
    assert!(policy.lifecycle.is_some(), "the lifecycle document of the bucket");
    assert_eq!(policy.lifecycle_updated_at, at(STAMP), "the stamp every version the walk queues is marked with");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_without_a_lifecycle_has_none_and_the_zero_stamp() {
    let (pools, _) = writable_pools(1, 4);
    bucket_with(&pools, None, false, false);

    let policy = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.expect("a bucket without a lifecycle is not an error");

    assert!(policy.lifecycle.is_none());
    assert!(policy.lifecycle_updated_at.is_zero());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_nobody_made_is_the_policy_of_a_bucket_that_is_not_versioned_and_has_no_lifecycle() {
    let (pools, _) = writable_pools(1, 4);

    let policy = BucketPolicy::load(&pools, &Ctx::background(), "nobody-made-this").await.expect("the walk evaluates what the bucket systems answer");

    assert!(policy.versioning.as_ref().is_some_and(|versioning| !versioning.versioned("any")), "no document, no versioning");
    assert!(policy.lifecycle.is_none());
}

/// A versioning system that answers every bucket with the same configuration, or refuses to answer.
struct Versioning(Option<versioning::Versioning>);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl s3lite_service_core::cmd::BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool {
        false
    }
    async fn prefix_enabled(&self, _: &str, _: &str) -> bool {
        false
    }
    async fn suspended(&self, _: &str) -> bool {
        false
    }
    async fn prefix_suspended(&self, _: &str, _: &str) -> bool {
        false
    }
    async fn get_value(&self, _: &str) -> Result<versioning::Versioning> {
        self.0.clone().ok_or_else(|| anyhow!("the versioning document cannot be read"))
    }
}

/// An object lock system that refuses to answer.
struct RefusingObjectLock;
s3lite_service_core::impl_hub_any!(RefusingObjectLock);

#[async_trait::async_trait]
impl s3lite_service_core::cmd::BucketObjectLockQueries for RefusingObjectLock {
    async fn get_value(&self, _: &str) -> Result<crate::internal::bucket::object::lock::Retention> {
        Err(anyhow!("the object lock document cannot be read"))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_whose_versioning_cannot_be_read_is_not_made() {
    let (pools, _) = writable_pools(1, 4);
    pools.deps.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(None))));

    let refused = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.err().expect("the walk does not decide without the versioning of the bucket");

    assert!(refused.to_string().contains("versioning document"), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_whose_lifecycle_cannot_be_read_from_the_drives_is_not_made() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some(("buckets/never-loaded/.metadata.bin".to_string(), StorageError::FileCorrupt)));
    pools.deps.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(Some(versioning::Versioning::default())))));

    let refused = BucketPolicy::load(&pools, &Ctx::background(), "never-loaded").await.err().expect("the metadata of the bucket is on drives that refuse to answer");

    assert!(s3lite_errkit::find::<_, BucketLifecycleNotFound>(&refused).is_none(), "a refusal of the drives is not the absence of a lifecycle: {refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_whose_object_lock_cannot_be_read_is_not_made() {
    let (pools, _) = writable_pools(1, 4);
    pools.deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(RefusingObjectLock)));

    let refused = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.err().expect("the walk does not decide without the retention of the bucket");

    assert!(refused.to_string().contains("object lock document"), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_rule_has_expired_is_evaluated_to_a_delete_and_the_tier_history_of_its_key_is_loaded_once() {
    let (pools, _) = writable_pools(1, 4);
    bucket_with(&pools, Some("<Expiration><Days>1</Days></Expiration>"), false, true);
    let policy = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.unwrap();
    let mut history = MigrationHistory::default();

    let old = policy.evaluate(&pools, &Ctx::background(), &version_of("old.txt", at(1_700_000_000)), &mut history).await.expect("the bucket has a lifecycle");
    assert!(old.event.action.delete(), "a version older than the rule's days expires: {:?}", old.event.action);
    assert_eq!(old.object_info.name, "old.txt");
    assert!(!old.versioned, "the bucket is not versioned");
    assert!(history.tier_loaded, "the history of the key was read before the decision");

    let young = policy.evaluate(&pools, &Ctx::background(), &version_of("young.txt", Timestamp::now()), &mut history).await.expect("the bucket has a lifecycle");
    assert!(!young.event.action.delete(), "a version written now is not due");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_of_a_versioned_bucket_is_evaluated_as_versioned() {
    let (pools, _) = writable_pools(1, 4);
    bucket_with(&pools, Some("<Expiration><Days>1</Days></Expiration>"), true, false);
    let policy = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.unwrap();

    let evaluated = policy.evaluate(&pools, &Ctx::background(), &version_of("old.txt", at(1_700_000_000)), &mut MigrationHistory::default()).await.expect("the bucket has a lifecycle");

    assert!(evaluated.versioned);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_a_lifecycle_evaluates_no_version_and_reads_no_history() {
    let (pools, _) = writable_pools(1, 4);
    bucket_with(&pools, None, false, false);
    let policy = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.unwrap();
    let mut history = MigrationHistory::default();

    let evaluated = policy.evaluate(&pools, &Ctx::background(), &version_of("old.txt", at(1_700_000_000)), &mut history).await;

    assert!(evaluated.is_none());
    assert!(!history.tier_loaded, "nothing was decided, so nothing was read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policy_of_a_bucket_whose_replication_set_cannot_be_read_is_not_made_although_the_rest_of_it_is_readable() {
    let (pools, _) = writable_pools(1, 4);
    pools.deps.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(Some(versioning::Versioning::default())))));
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(crate::erasure_server_pool_lifecycle::UnreadableDocument::Replication)));

    let refused = BucketPolicy::load(&pools, &Ctx::background(), WRITABLE_BUCKET).await.err().expect("the walk does not decide without the replication set of the bucket");

    assert!(s3lite_errkit::has(&refused, &StorageError::DiskNotFound), "{refused:#}");
}
