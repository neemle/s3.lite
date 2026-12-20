//! What a put prepares before it commits: the size guard, the file info of the new version,
//! the coder it needs, the state a replica re-reads, and the repair the commit queues.
use crate::erasure_object::drive_layout::DriveLayout;
use crate::erasure_object::put_object::PutObject;
use crate::erasure_object::staged_object::StagedObject;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::object_version_revision_tests::object_info;
use crate::prelude::HashMap;
use crate::restore_generation_tests::{erasure_set, missing_version};
use crate::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use s3lite_erasure::cmd::ShardError;
use std::sync::{Arc, Mutex};

// A put of "report.csv" into the set of the test, before any of its steps ran.
fn put_on<'set>(set: &'set ErasureObjects, options: ObjectOptions) -> PutObject<'set> {
    PutObject { erasure_objects: set, bucket: "reports", object: "report.csv", options, precondition_lock: None, temp_object: None }
}

// The four drive set of a bucket that holds nothing yet.
fn empty_set() -> ErasureObjects {
    erasure_set((0..4).map(|_| missing_version()).collect())
}

#[tokio::test]
async fn a_size_below_the_unknown_marker_is_refused() {
    assert!(PutObject::check_size(-1).is_ok(), "-1 says the size was never announced");
    assert!(PutObject::check_size(0).is_ok());
    let error = PutObject::check_size(-2).err().unwrap();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
}

#[tokio::test]
async fn the_replicated_ssec_checksum_moves_out_of_the_metadata_into_the_file_info() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions { versioned: true, ..Default::default() });
    let layout = DriveLayout { data_drives: 2, parity_drives: 2, write_quorum: 2 };
    let mut user_defined = HashMap::from([(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), STANDARD.encode(b"the replicated checksum"))]);

    let file_info = put.new_object_file_info(&layout, &mut user_defined).unwrap();

    assert_eq!(file_info.checksum.as_deref(), Some(&b"the replicated checksum"[..]));
    assert!(!file_info.version_id.is_empty(), "a versioned bucket mints a version for the new object");
    assert!(!user_defined.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER), "the checksum header never reaches the stored metadata");
    assert_eq!(file_info.erasure.distribution.len(), 4);
}

#[tokio::test]
async fn a_replicated_ssec_checksum_that_is_not_base64_is_dropped() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions { version_id: "the-version".into(), ..Default::default() });
    let layout = DriveLayout { data_drives: 2, parity_drives: 2, write_quorum: 2 };
    let mut user_defined = HashMap::from([(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), "not base64 at all !!".to_string())]);

    let file_info = put.new_object_file_info(&layout, &mut user_defined).unwrap();

    assert!(file_info.checksum.is_none(), "an unreadable checksum is not stored as bytes");
    assert_eq!(file_info.version_id, "the-version");
    assert!(!user_defined.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER), "the header is dropped either way");
}

#[tokio::test]
async fn a_coder_cannot_be_built_for_a_version_without_data_blocks() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions::default());
    let mut file_info = object_info();
    file_info.erasure.data_blocks = 0;

    let error = put.erasure_coder(&file_info).err().unwrap();

    assert!(s3lite_errkit::has(&error, &ShardError::Invalid("no data shards")), "{error:#}");
}

#[tokio::test]
async fn the_encoding_buffer_is_one_block_only_for_a_full_or_unknown_size() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions::default());
    assert_eq!(put.encoding_buffer(-1, 16).len(), 16, "an unknown size writes whole blocks");
    assert_eq!(put.encoding_buffer(32, 16).len(), 16, "a body over one block writes whole blocks");
    assert_eq!(put.encoding_buffer(3, 16).len(), 3, "a short body keeps its own length");
    assert_eq!(put.encoding_buffer(0, 16).len(), 1, "an empty body still needs one byte to reach EOF");
}

#[tokio::test]
async fn a_replica_re_reads_the_lock_and_the_tags_the_destination_already_had() {
    let set = empty_set();
    let stored_stamp = "2026-01-02T03:04:05.000000000Z";
    let existing = ObjectInfo {
        user_defined: HashMap::from([
            (legal_hold_key(), "OFF".to_string()),
            (legal_hold_timestamp_key(), stored_stamp.to_string()),
            (tagging_timestamp_key(), stored_stamp.to_string()),
        ]),
        user_tags: "env=prod".to_string(),
        ..Default::default()
    };
    let mut put = put_on(&set, ObjectOptions {
        replica_lock_reconcile: true,
        user_defined: HashMap::from([
            (legal_hold_key(), "ON".to_string()),
            (legal_hold_timestamp_key(), "2026-01-01T00:00:00.000000000Z".to_string()),
        ]),
        ..Default::default()
    });

    put.reconcile_replica_state(&existing);

    let merged = &put.options.user_defined;
    assert_eq!(merged.get(&legal_hold_key()).map(String::as_str), Some("OFF"), "the stored hold is newer than the incoming one");
    assert_eq!(merged.get(&legal_hold_timestamp_key()).map(String::as_str), Some(stored_stamp));
    assert_eq!(merged.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("env=prod"), "the stored tags survive the replica write");
    assert_eq!(merged.get(&tagging_timestamp_key()).map(String::as_str), Some(stored_stamp));
    assert!(!merged.contains_key(&mode_key()), "the incoming write carries no retention");
}

#[tokio::test]
async fn a_caller_that_holds_the_namespace_lock_is_not_locked_again() {
    let set = empty_set();
    let mut put = put_on(&set, ObjectOptions { no_lock: true, check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });

    put.lock_for_preconditions().await.unwrap();

    assert!(put.precondition_lock.is_none(), "the caller already holds the lock");
}

#[tokio::test]
async fn a_destination_answering_with_another_error_refuses_the_write() {
    let set = empty_set();
    let lookup: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err::<ObjectInfo, _>(anyhow::Error::new(StorageError::FileCorrupt)) }));
    let mut put = put_on(&set, ObjectOptions {
        replica_object_info: Some(lookup),
        check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))),
        ..Default::default()
    });

    let error = put.check_preconditions().await.err().unwrap();

    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "a destination that is damaged is neither absent nor a passed condition: {error:#}");
    assert!(put.precondition_lock.is_some(), "the write lock is held while the destination is read");
    put.clean_up().await;
}

#[tokio::test]
async fn a_condition_on_a_missing_object_refuses_only_an_if_match_request() {
    let set = empty_set();
    let missing = || Err::<ObjectInfo, anyhow::Error>(anyhow::Error::new(StorageError::FileNotFound));

    let put = put_on(&set, ObjectOptions { has_if_match: true, check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });
    let error = put.evaluate_precondition(missing()).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "If-Match cannot pass against nothing: {error:#}");

    let put = put_on(&set, ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });
    assert!(put.evaluate_precondition(missing()).await.unwrap().is_none(), "If-None-Match proceeds against nothing");

    let put = put_on(&set, ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { true }))), ..Default::default() });
    let error = put.evaluate_precondition(Ok(ObjectInfo::default())).await.err().unwrap();
    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "{error:#}");
}

#[tokio::test]
async fn a_rename_that_found_nothing_staged_reports_a_disconnected_client() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions::default());

    let lost = put.rename_error(anyhow::Error::new(StorageError::FileNotFound));
    assert!(lost.downcast_ref::<IncompleteBody>().is_some(), "{lost:#}");

    let other = put.rename_error(anyhow::Error::new(StorageError::FaultyDisk));
    assert!(other.downcast_ref::<IncompleteBody>().is_none(), "any other failure stays the drive's own: {other:#}");
}

#[tokio::test]
async fn a_write_that_asked_for_a_server_side_checksum_fails_without_one() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions { want_server_side_checksum_type: hash::CHECKSUM_CRC32_C, ..Default::default() });
    let reader = PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None };

    let error = put.server_side_checksum(&reader).err().unwrap();

    assert!(error.to_string().contains("server-side checksum missing"), "{error:#}");
}

#[tokio::test]
async fn a_version_disparity_after_the_rename_queues_a_repair_for_the_set() {
    let set = empty_set();
    let queued: Arc<Mutex<Vec<PartialOperation>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = queued.clone();
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(Box::new(move |operation| {
        capture.lock().unwrap().push(operation);
    }))));
    let put = put_on(&set, ObjectOptions::default());
    let staged = StagedObject {
        user_defined: HashMap::new(),
        file_info: object_info(),
        parts_metadata: Vec::new(),
        online_disks: Vec::new(),
        inline_buffers: Vec::new(),
        write_quorum: 2,
        temp_object: "staged-object".to_string(),
        size: 4,
    };

    put.queue_heal(b"the versions of the set".to_vec(), &staged);

    let queued = queued.lock().unwrap();
    let [operation] = queued.as_slice() else { panic!("one repair queued for the versions of the set") };
    assert_eq!((operation.bucket.as_str(), operation.object.as_str()), ("reports", "report.csv"));
    assert_eq!(operation.versions, b"the versions of the set");
    assert_eq!((operation.set_index, operation.pool_index), (0, 0), "the repair names the set that wrote the disparity");
}

#[tokio::test]
async fn a_destination_that_reports_a_missing_version_is_taken_as_absent() {
    let set = empty_set();
    let version_gone: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err::<ObjectInfo, _>(anyhow::Error::new(StorageError::FileVersionNotFound)) }));
    let mut put = put_on(&set, ObjectOptions { replica_object_info: Some(version_gone), check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });

    put.check_preconditions().await.unwrap();

    assert!(put.precondition_lock.is_some(), "the version was read away under the write lock");
    put.clean_up().await;

    let object_gone: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err::<ObjectInfo, _>(anyhow::Error::new(StorageError::FileNotFound)) }));
    let mut put = put_on(&set, ObjectOptions { replica_object_info: Some(object_gone), check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });
    put.check_preconditions().await.unwrap();
    put.clean_up().await;
}

#[tokio::test]
async fn a_request_without_a_condition_function_takes_a_failed_destination_as_absent() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions::default());

    let missing = Err::<ObjectInfo, anyhow::Error>(anyhow::Error::new(StorageError::FileNotFound));
    assert!(put.evaluate_precondition(missing).await.unwrap().is_none(), "nothing to compare the request against");
}

#[tokio::test]
async fn a_condition_that_passes_hands_the_stored_object_back() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() });

    let stored = ObjectInfo { name: "report.csv".into(), ..Default::default() };
    let existing = put.evaluate_precondition(Ok(stored)).await.unwrap().unwrap();

    assert_eq!(existing.name, "report.csv", "the write may go on knowing what it overwrites");
}

#[tokio::test]
async fn a_write_that_is_not_a_replica_keeps_the_lock_state_it_was_given() {
    let set = empty_set();
    let mut put = put_on(&set, ObjectOptions { user_defined: HashMap::from([(legal_hold_key(), "ON".to_string())]), ..Default::default() });
    let existing = ObjectInfo { user_defined: HashMap::from([(legal_hold_key(), "OFF".to_string())]), ..Default::default() };

    put.reconcile_replica_state(&existing);

    assert_eq!(put.options.user_defined.get(&legal_hold_key()).map(String::as_str), Some("ON"), "only a replica write re-reads the stored state");
}

// What the shard files take of the object is laid out before anything is written: a length no shard file can have stops
// the write there.
#[tokio::test]
async fn a_body_of_a_length_no_shard_file_can_have_is_refused_before_any_write() {
    let set = empty_set();
    let mut put = put_on(&set, ObjectOptions::default());
    for (size, actual_size) in [(-2, 4), (4, -2)] {
        let source = hash::new_reader(
            &s3lite_ctx::Ctx::background(),
            Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"data".to_vec())))),
            hash::Options { size, actual_size, ..Default::default() },
        )
        .unwrap();
        let reader = PutObjReader { reader: Some(Arc::new(source)), raw_reader: None, checksum_reader: None, seal_md5_fn: None };
        let mut staged = StagedObject {
            user_defined: HashMap::new(),
            file_info: new_file_info("report.csv", 2, 2),
            parts_metadata: Vec::new(),
            online_disks: Vec::new(),
            inline_buffers: Vec::new(),
            write_quorum: 2,
            temp_object: String::new(),
            size: 4,
        };
        assert!(put.write_shards(&reader, &mut staged).await.is_err(), "{size} {actual_size}");
        assert!(staged.inline_buffers.is_empty());
    }
}
