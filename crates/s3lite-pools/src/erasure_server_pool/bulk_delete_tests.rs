//! The bulk delete of one bucket: what a single request that names many objects answers for each of
//! them, which names it refuses before a drive is touched, and which pool's answer it keeps.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::prelude::Error;

pub(super) const FIRST: &[u8] = b"the bytes of the first object";
pub(super) const SECOND: &[u8] = b"the bytes of the second object, which is longer";

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
pub(super) fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The names of one DELETE request, each with the version it names (empty for the name itself).
pub(super) fn to_delete(names: &[(&str, &str)]) -> Vec<ObjectToDelete> {
    names
        .iter()
        .map(|(name, version_id)| ObjectToDelete {
            object_v: ObjectV { object_name: (*name).to_string(), version_id: (*version_id).to_string() },
            ..Default::default()
        })
        .collect()
}

pub(super) async fn write(pools: &ErasureServerPools, object: &str, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

pub(super) async fn delete(pools: &ErasureServerPools, ctx: &Ctx, names: &[(&str, &str)], options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
    pools.delete_objects(ctx, WRITABLE_BUCKET, to_delete(names), options).await
}

pub(super) async fn info_of(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, options).await.unwrap()
}

pub(super) async fn read_failure(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> Error {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, options).await.unwrap_err()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_all_versions_is_refused_for_every_name_of_the_request() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let purge = ObjectOptions { delete_all_versions: true, ..Default::default() };
    let (deleted, errs) = delete(&pools, &ctx, &[("first.txt", ""), ("second.txt", "")], purge).await;

    assert_eq!(errs.len(), 2);
    for err in errs.iter() {
        let err = err.as_ref().expect("every name of a purge keeps its own answer");
        assert!(s3lite_errkit::find::<_, NotImplemented>(err).is_some(), "the pools purge one version at a time: {err:#}");
    }
    assert!(deleted.iter().all(|object| object.object_name.is_empty()), "a refused purge never looked at a name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_name_of_one_request_that_holds_an_object_is_deleted_and_reported_as_found() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "first.txt", FIRST, Default::default()).await;
    write(&pools, "second.txt", SECOND, Default::default()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[("first.txt", ""), ("second.txt", "")], Default::default()).await;

    assert!(errs.iter().all(Option::is_none), "both names were deleted: {errs:?}");
    assert_eq!(deleted[0].object_name, "first.txt");
    assert!(deleted[0].found, "the pool that held the name says so");
    assert_eq!(deleted[1].object_name, "second.txt");
    assert!(deleted[1].found);

    assert!(is_err_object_not_found(&read_failure(&pools, "first.txt", Default::default()).await), "the first name is gone");
    assert!(is_err_object_not_found(&read_failure(&pools, "second.txt", Default::default()).await), "the second name is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_holds_nothing_is_deleted_without_an_error() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[("never-written.txt", "")], Default::default()).await;

    assert!(errs[0].is_none(), "a name that is not there is not an error: {errs:?}");
    assert_eq!(deleted[0].object_name, "never-written.txt");
    assert!(!deleted[0].delete_marker, "a bucket that is not versioned removes data instead of leaving a marker");
    assert!(deleted[0].version_id.is_empty() && deleted[0].delete_marker_version_id.is_empty(), "nothing was removed and nothing was written");
    // A drive that answers that the name is absent is not an error for a physical removal, and a
    // delete that reached no error counts as done: the answer says the name was found.
    assert!(deleted[0].found, "the delete of a name that is not there ends without an error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_the_request_cannot_carry_keeps_its_error_and_the_other_names_are_deleted_anyway() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "kept.txt", FIRST, Default::default()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[("", ""), ("kept.txt", "")], Default::default()).await;

    let err = errs[0].as_ref().expect("an empty name is refused before a drive is touched");
    assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(err).is_some(), "the name itself is the problem: {err:#}");
    assert!(errs[1].is_none(), "the other name of the request is deleted anyway: {errs:?}");
    assert!(deleted[1].found);
    assert!(is_err_object_not_found(&read_failure(&pools, "kept.txt", Default::default()).await), "the name that passed the check is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_of_a_versioned_bucket_answers_the_marker_it_left() {
    let (pools, _) = writable_pools(1, 4);
    let written = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, "")], versioned()).await;

    assert!(errs[0].is_none(), "a marker is a write, not an error: {errs:?}");
    assert!(deleted[0].delete_marker, "a versioned bucket hides a name with a marker instead of removing it");
    assert!(!deleted[0].delete_marker_version_id.is_empty(), "the marker is a version of its own");
    assert_eq!(deleted[0].version_id, "", "the request named the name, not a version");
    assert!(deleted[0].delete_marker_m_time.time.is_some(), "the marker carries the time it was written");

    let hidden = read_failure(&pools, WRITABLE_OBJECT, versioned()).await;
    assert!(is_err_object_not_found(&hidden), "the name now answers nothing: {hidden:#}");
    let kept = info_of(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version the marker hides is still readable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_names_a_version_removes_that_version_and_keeps_the_newer_one() {
    let (pools, _) = writable_pools(1, 4);
    let first = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;
    let second = write(&pools, WRITABLE_OBJECT, SECOND, versioned()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, &first.version_id)], versioned()).await;

    assert!(errs[0].is_none(), "the named version was removed: {errs:?}");
    assert!(deleted[0].found, "the pool held exactly that version");
    assert_eq!(deleted[0].version_id, first.version_id);
    assert!(!deleted[0].delete_marker, "a named version is data, not a marker");

    let gone = read_failure(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: first.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "the version the request named is gone: {gone:#}");
    assert_eq!(info_of(&pools, WRITABLE_OBJECT, versioned()).await.version_id, second.version_id, "the newer version still stands for the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_was_stopped_before_the_lock_is_taken_fails_every_name_of_it() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "first.txt", FIRST, Default::default()).await;

    let ctx = Ctx::background();
    ctx.cancel();
    let (deleted, errs) = delete(&pools, &ctx, &[("first.txt", ""), ("second.txt", "")], Default::default()).await;

    for err in errs.iter() {
        let err = err.as_ref().expect("every name of a stopped request keeps the same failure");
        assert!(s3lite_errkit::find::<_, s3lite_ctx::CtxError>(err).is_some(), "the bulk lock was never taken: {err:#}");
    }
    assert!(deleted.iter().all(|object| !object.found), "a stopped request deleted nothing");
    assert_eq!(info_of(&pools, "first.txt", Default::default()).await.size, FIRST.len() as i64, "the object of the stopped request is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_two_pools_answers_the_marker_of_the_name_it_held() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, "")], versioned()).await;

    assert!(errs[0].is_none(), "a marker is a write, not an error: {errs:?}");
    assert!(deleted[0].delete_marker, "a versioned bucket is deleted in every pool with a marker");
    assert_ne!(deleted[0].delete_marker_version_id, written.version_id, "the marker is a new version, not the one it hides");
    assert!(is_err_object_not_found(&read_failure(&pools, WRITABLE_OBJECT, versioned()).await), "the name now answers nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_across_two_pools_removes_the_version_that_was_named_and_keeps_the_other() {
    let (pools, _) = writable_pools(2, 4);
    let first = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;
    let second = write(&pools, WRITABLE_OBJECT, SECOND, versioned()).await;

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, &first.version_id)], versioned()).await;

    assert!(errs[0].is_none(), "the version was removed in the pool that holds it: {errs:?}");
    assert!(deleted[0].found, "the answer of the pool that held the version is the one kept");
    assert_eq!(deleted[0].version_id, first.version_id);
    assert!(!deleted[0].delete_marker, "a named version is data, not a marker");

    let gone = read_failure(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: first.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "the named version is gone: {gone:#}");
    assert_eq!(info_of(&pools, WRITABLE_OBJECT, versioned()).await.version_id, second.version_id, "the newer version still stands for the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_a_version_in_a_pool_that_lost_its_delete_quorum_removes_nothing() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;
    // Two of the four drives of every set stop answering: enough drives remain to read the object,
    // too few to delete it.
    for drive in drives.iter().filter(|drive| drive.endpoint.disk_idx < 2) {
        drive.go_offline();
    }

    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, &written.version_id)], versioned()).await;

    let err = errs[0].as_ref().expect("a pool that cannot delete its copy refuses the whole removal");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(err).is_some(), "the version would be left without its copy: {err:#}");
    assert!(!deleted[0].found, "no pool reported the version as deleted");
    let kept = info_of(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the refused delete left the version where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_that_carries_an_ilm_expiry_no_rule_of_the_bucket_supports_keeps_its_error() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;

    let expiry = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, &written.version_id)], expiry).await;

    let err = errs[0].as_ref().expect("an expiry of a version is checked with the versions of every pool");
    assert!(s3lite_errkit::find::<_, LifecycleError>(err).is_some(), "the bucket carries no ILM rule, so the expiry cannot apply: {err:#}");
    assert!(!deleted[0].found, "a rejected expiry deletes nothing");
    let kept = info_of(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the rejected expiry left the version where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_whose_names_are_all_refused_keeps_every_error_and_touches_no_drive() {
    let (pools, drives) = writable_pools(2, 4);

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("", ""), ("", "")], Default::default()).await;

    for err in &errs {
        let err = err.as_ref().expect("an empty name is refused");
        assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(err).is_some(), "{err:#}");
    }
    assert!(deleted.iter().all(|object| !object.found));
    assert!(drives.iter().all(|drive| drive.deleted_versions.lock().is_empty()), "no drive was asked to delete anything");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_two_pools_answers_the_pool_that_holds_the_name_when_the_first_pool_holds_nothing() {
    let (pools, _) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(deleted[0].found, "the answer of the first pool, which held nothing, is replaced by the answer of the pool that did");
    assert!(is_err_object_not_found(&read_failure(&pools, "second-pool.txt", Default::default()).await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pool_that_cannot_answer_for_a_name_makes_the_request_refuse_it_and_keeps_the_copy_of_the_pool_that_holds_it() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0 && drive.endpoint.disk_idx < 3) {
        drive.go_offline();
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    let err = errs[0].as_ref().expect("a pool that cannot say whether it holds a copy may hold the only one: the removal is refused");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(err).is_some(), "{err:#}");
    assert!(!deleted[0].found);
    assert_eq!(info_of(&pools, "second-pool.txt", Default::default()).await.size, FIRST.len() as i64, "the copy of the second pool is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pool_that_lost_half_of_its_drives_does_not_hide_the_removal_made_in_the_pool_that_holds_the_name() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0 && drive.endpoint.disk_idx < 2) {
        drive.go_offline();
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    assert!(errs[0].is_none(), "the pool that holds the name removed it: {errs:?}");
    assert!(deleted[0].found);
    assert!(is_err_object_not_found(&read_failure(&pools, "second-pool.txt", Default::default()).await));
}

/// The bucket of the fixture, versioned, with a rule that ages every noncurrent version by a day.
pub(super) fn noncurrent_versions_expire_after_a_day(pools: &ErasureServerPools) {
    let xml = "<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
    let created = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created,
            lifecycle_config: Some(std::sync::Arc::new(crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts"))),
            versioning_config: Some(std::sync::Arc::new(crate::internal::bucket::versioning::Versioning { status: crate::internal::bucket::versioning::ENABLED.into(), ..Default::default() })),
            ..Default::default()
        },
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_that_carries_an_ilm_expiry_the_rule_supports_removes_the_noncurrent_versions_it_names() {
    let (pools, _) = writable_pools(2, 4);
    noncurrent_versions_expire_after_a_day(&pools);
    let mut written = Vec::new();
    for secs in [1_700_000_000, 1_700_000_100, 1_700_000_200] {
        written.push(write(&pools, WRITABLE_OBJECT, FIRST, ObjectOptions { versioned: true, m_time: s3lite_time::Timestamp::from_secs_nanos(secs, 0), ..Default::default() }).await);
    }

    let expiry = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let (deleted, errs) = delete(&pools, &Ctx::background(), &[(WRITABLE_OBJECT, &written[0].version_id), (WRITABLE_OBJECT, &written[1].version_id)], expiry).await;

    assert!(errs.iter().all(Option::is_none), "both versions are noncurrent and due: {errs:?}");
    assert!(deleted.iter().all(|object| object.found), "both removals were reported");
    for gone in &written[..2] {
        let error = read_failure(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: gone.version_id.clone(), ..Default::default() }).await;
        assert!(is_err_version_not_found(&error), "{error:#}");
    }
    assert_eq!(info_of(&pools, WRITABLE_OBJECT, versioned()).await.version_id, written[2].version_id, "the latest version is not what the rule expires");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_the_first_pool_cannot_write_is_replaced_by_the_marker_the_other_pool_wrote() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, versioned()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0) {
        drive.delete_failures.lock().push_back(StorageError::DiskFull);
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], versioned()).await;

    assert!(errs[0].is_none(), "the pool that wrote the marker answers for the name: {errs:?}");
    assert!(deleted[0].found && deleted[0].delete_marker, "{:?}", deleted[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_no_pool_can_write_keeps_the_error_of_the_first_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, "second-pool.txt", FIRST, versioned()).await;
    for drive in &drives {
        drive.delete_failures.lock().push_back(StorageError::DiskFull);
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], versioned()).await;

    let err = errs[0].as_ref().expect("no pool wrote the marker");
    assert!(!is_err_object_not_found(err), "{err:#}");
    assert!(!deleted[0].found, "{:?}", deleted[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_a_version_only_the_second_pool_holds_answers_that_the_version_was_found() {
    let (pools, _) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    let written = pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, versioned()).await.unwrap();

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", &written.version_id)], versioned()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(deleted[0].found, "the first pool held no such version; the answer of the pool that did is the one kept");
    assert_eq!(deleted[0].version_id, written.version_id);
    let gone = read_failure(&pools, "second-pool.txt", ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "the named version is gone: {gone:#}");
}
