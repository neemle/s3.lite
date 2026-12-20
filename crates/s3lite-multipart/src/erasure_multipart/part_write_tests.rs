use super::*;
use crate::erasure_multipart::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set, upload_body, upload_body_of_size};

fn part_writer(set: &ErasureObjects) -> PartWrite<'_> {
    PartWrite {
        set,
        part: PartRef { upload: UploadRef::new(BUCKET, OBJECT, "existing-id"), part_id: 1 },
        options: ObjectOptions::default(),
        file_info: new_file_info(OBJECT, 2, 2),
        online_disks: set.get_disks(),
        write_quorum: 3,
        upload_id_path: "object-hash/existing-id".into(),
        part_suffix: "part.1".into(),
        tmp_part_path: "temporary-id/part.1".into(),
        expected_checksum_type: hash::CHECKSUM_NONE,
        checksum_enabled: false,
    }
}

#[test]
fn buffers_fit_empty_short_streaming_and_legacy_erasure_blocks() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    for (block, size, expected_len) in [
        (BLOCK_SIZE_V2, 0, 1),
        (BLOCK_SIZE_V2, 23, 23),
        (BLOCK_SIZE_V2, -1, BLOCK_SIZE_V2),
        (BLOCK_SIZE_V1, -1, BLOCK_SIZE_V1),
    ] {
        writer.file_info.erasure.block_size = block;
        let buffer = writer.io_buffer(size);
        assert_eq!(buffer.len(), expected_len as usize);
        writer.recycle_buffer(size, buffer);
    }
}

#[test]
fn compressed_part_retains_the_reported_actual_size_and_index() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    let scheme = COMPRESSION_ALGORITHM_V2;
    writer.file_info.metadata.insert(format!("{RESERVED_METADATA_PREFIX}compression"), scheme.into());
    writer.options.preserve_e_tag = "d41d8cd98f00b204e9800998ecf8427e-1".into();
    writer.options.index_cb = Some(Arc::new(|| vec![1, 2]));
    let written = writer.part_info(&mut upload_body_of_size(b"", -1), 23).unwrap();
    assert_eq!((written.size, written.actual_size), (23, -1));
    assert_eq!(written.e_tag, writer.options.preserve_e_tag);
    assert_eq!(written.index, [1, 2]);
}

#[test]
fn encrypted_part_length_comes_from_ciphertext_and_refuses_a_truncated_package() {
    use crate::internal::crypto::Type as _;

    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    let sealed = crypto::ObjectKey([2; 32]).seal(
        &[1; 32],
        [3; 32],
        &crypto::SSEC.string(),
        crypto::ObjectPath { bucket: BUCKET, object: OBJECT },
    );
    writer.file_info.metadata = crypto::SSEC.create_metadata(None, &sealed);
    let length = sio::encrypted_size(27).unwrap() as i64;
    let stored = writer.part_info(&mut upload_body_of_size(b"", length), length).unwrap();
    assert_eq!((stored.size, stored.actual_size), (length, 27));
    let error = writer.part_info(&mut upload_body(b""), 16).unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered), "{error:#}");
}

#[test]
fn unbounded_uncompressed_part_uses_the_written_byte_count() {
    let (set, _) = erasure_set();
    let writer = part_writer(&set);
    let part = writer.part_info(&mut upload_body_of_size(b"scan", -1), 4).unwrap();
    assert_eq!((part.size, part.actual_size), (4, 4));
}

#[tokio::test]
async fn a_completion_lock_timeout_releases_the_waiting_part_lock() {
    let (mut set, _) = erasure_set();
    let deadline = Duration::from_millis(20);
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout = new_dynamic_timeout(deadline, deadline);
    let mut writer = part_writer(&set);
    let upload_path = path_join(&[OBJECT, writer.part.upload.upload_id]);
    let completion_lock = set.new_ns_lock(BUCKET, &upload_path);
    let held = completion_lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();

    let error = writer.rename_into_upload(&ObjectPartInfo::default(), "part.1").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    completion_lock.unlock_exclusive(held);

    let part_path = path_join(&[&upload_path, "1"]);
    let part_lock = set.new_ns_lock(BUCKET, &part_path);
    let next = part_lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();
    part_lock.unlock_exclusive(next);
}

#[tokio::test]
async fn a_part_rename_times_out_when_the_same_part_is_already_being_published() {
    let (mut set, _) = erasure_set();
    let deadline = Duration::from_millis(20);
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout = new_dynamic_timeout(deadline, deadline);
    let mut writer = part_writer(&set);
    let upload = writer.part.upload.upload_id;
    let path = path_join(&[OBJECT, upload, "1"]);
    let lock = set.new_ns_lock(BUCKET, &path);
    let held = lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();
    let error = writer.rename_into_upload(&ObjectPartInfo::default(), "part.1").await.unwrap_err();
    lock.unlock_exclusive(held);
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn part_encoding_reports_quorum_loss_if_all_drives_drop_after_metadata_is_read() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    writer.online_disks.fill(None);
    let error = writer.write(&mut upload_body(b"photo")).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn writing_a_part_rejects_a_damaged_erasure_block_size() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    writer.file_info.erasure.block_size = 0;
    let error = writer.write(&mut upload_body(b"photo")).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_is_refused_when_buffered_shards_fail_before_their_writers_close() {
    let (set, drives) = erasure_set();
    let mut writer = part_writer(&set);
    let first_close = Ctx::background();
    for (index, drive) in drives.iter().enumerate() {
        // The first drive reaches EOF before the others fail with buffered bytes still unread.
        drive.fail_with_shards_buffered(&first_close, index == 0);
    }
    let error = writer.write(&mut upload_body(b"photo")).await.unwrap_err();
    let denied = s3lite_errkit::find::<_, PrefixAccessDenied>(&error).expect("write denied");
    assert_eq!((denied.bucket.as_str(), denied.object.as_str()), (BUCKET, OBJECT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writing_a_part_without_a_finalized_logical_checksum_keeps_it_unpublished() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    writer.checksum_enabled = true;
    writer.expected_checksum_type = hash::CHECKSUM_CRC32;
    let logical_body = upload_body(b"plaintext");
    let logical_reader = logical_body.reader.unwrap();
    logical_reader.add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
    let mut stored_body = upload_body(b"stored stream");
    stored_body.set_checksum_reader(Some(logical_reader));
    let error = writer.write(&mut stored_body).await.unwrap_err();
    assert!(error.to_string().contains("checksum missing after reading part"), "{error:#}");
}

// What the shard files take of the part is laid out before anything is written: a length no shard file can have stops the
// write there.
#[tokio::test]
async fn a_part_of_a_length_no_shard_file_can_have_is_refused_before_any_write() {
    let (set, _) = erasure_set();
    let mut writer = part_writer(&set);
    let erasure = new_erasure(&GLOBAL_CONTEXT, 2, 2, BLOCK_SIZE_V2).unwrap();
    let mut buffer = Vec::new();

    let outcome = writer.encode(&upload_body_of_size(b"", -2), &erasure, &mut buffer).await;

    assert!(outcome.is_err());
}
