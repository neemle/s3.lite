//! The copy of one version that a data movement makes: the version a pool loses is read out of that
//! pool and written into the pools that stay, as a single object or as the multipart upload it was,
//! keeping the entity tag, the parts and the metadata it already had, and the upload it leaves behind
//! when one of those writes is refused.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_migration::{migration_version_key, ObjectCopy};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_errkit::find as find_err;
use tokio::io::AsyncReadExt;

/// The name a movement copies, and the label the movement names its errors with.
const MOVED: &str = "archive/moved.bin";
const LABEL: &str = "decommissionObject";
/// A completion applies the S3 part rule: every part but the last is at least 5 MiB.
const FIRST_PART_LEN: usize = 5 * 1024 * 1024;
const SECOND_PART: &[u8] = b"and its second part";

/// The bytes of a part large enough that a completion accepts it as a non-final part.
fn first_part() -> Vec<u8> {
    (0..FIRST_PART_LEN).map(|index| (index % 251) as u8).collect()
}

/// The write of one single-part object into one named pool, as the pool that loses the data holds it.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, object: &str, bytes: &[u8]) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default()).await.unwrap()
}

/// The multipart upload of two parts completed in one named pool: the joined entity tag of the
/// completion is what makes the copy of that version go the multipart way.
async fn write_multipart_into_pool(pools: &ErasureServerPools, pool: usize, object: &str) -> ObjectInfo {
    let ctx = Ctx::background();
    let set = &pools.server_pools[pool];
    let upload = set.new_multipart_upload(&ctx, WRITABLE_BUCKET, object, Default::default()).await.unwrap().upload_id;
    let first = first_part();
    let mut parts = Vec::new();
    for (part_id, bytes) in [(1, first.as_slice()), (2, SECOND_PART)] {
        let mut body = body_of(bytes);
        let part = set
            .put_object_part(PartRef { upload: UploadRef::new(WRITABLE_BUCKET, object, &upload), part_id }, &mut body, Default::default())
            .await
            .unwrap();
        parts.push(CompletePart { part_number: part.part_number, e_tag: part.e_tag, size: part.size, ..Default::default() });
    }
    set.complete_multipart_upload(UploadRef::new(WRITABLE_BUCKET, object, &upload), parts, Default::default()).await.unwrap()
}

/// The reader a data movement opens on the pool it moves the version out of, exactly as the walk of a
/// pool opens it (decommission_entry_move.rs:143-152): the version addressed, no decryption, no audit
/// log and no namespace lock of its own, because the copy takes the locks of the write it makes. A
/// reader that keeps the read lock of the name blocks the completion of that copy.
async fn open_source(pools: &ErasureServerPools, pool: usize, object: &str) -> GetObjectReader {
    let options = ObjectOptions {
        version_id: migration_version_key(&info_in_pool(pools, pool, object).await.version_id),
        no_decryption: true,
        no_lock: true,
        no_audit_log: true,
        ..Default::default()
    };
    let encoded = encode_dir_object(object);
    pools.server_pools[pool].get_object_n_info(ObjectRef::new(WRITABLE_BUCKET, &encoded), None, &http::HeaderMap::default(), options).await.unwrap()
}

/// The copy of the version the reader carries, out of the pool it was read from.
async fn copy_out_of(pools: &ErasureServerPools, source_pool: usize, reader: &mut GetObjectReader, part_checksums: bool) -> Result<()> {
    let ctx = Ctx::background();
    let info = reader.obj_info.clone();
    ObjectCopy { pools, ctx: &ctx, bucket: WRITABLE_BUCKET, source_pool, object_info: &info, label: LABEL, part_checksums }.run(reader).await
}

/// The version one named pool holds of the name, as the pool itself answers it.
async fn info_in_pool(pools: &ErasureServerPools, pool: usize, object: &str) -> ObjectInfo {
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, ObjectOptions::default()).await.unwrap()
}

/// The bytes one named pool answers for the name.
async fn read_from_pool(pools: &ErasureServerPools, pool: usize, object: &str) -> Vec<u8> {
    let mut reader = open_source(pools, pool, object).await;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

/// The mark of a pool that is being drained: the pools layer stops writing to it, so a movement
/// that names it as its source is placed on one of the pools that stay.
fn drain_a_pool(pools: &ErasureServerPools, index: usize) {
    let mut meta = pools.pool_meta.write();
    meta.dont_save = true;
    while meta.pools.len() <= index {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[index].decommission = Some(PoolDecommissionInfo::default());
}

/// The uploads one named pool still holds open.
async fn open_uploads(pools: &ErasureServerPools, pool: usize, object: &str) -> Vec<String> {
    let ctx = Ctx::background();
    pools.server_pools[pool]
        .list_multipart_uploads_exact(&ctx, WRITABLE_BUCKET, object)
        .await
        .unwrap()
        .uploads
        .into_iter()
        .map(|upload| upload.upload_id)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_single_version_lands_in_a_pool_that_is_not_the_one_it_came_from() {
    let (pools, _) = writable_pools(2, 4);
    let held = write_into_pool(&pools, 0, MOVED, WRITABLE_BYTES).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;

    copy_out_of(&pools, 0, &mut reader, false).await.expect("the copy of a single version into the pool that stays is answered");

    let copied = info_in_pool(&pools, 1, MOVED).await;
    assert_eq!(copied.size, held.size, "the copy holds the same content as the version it was read from");
    assert_eq!(copied.e_tag, held.e_tag, "the copy keeps the entity tag of the version it was read from");
    assert_eq!(read_from_pool(&pools, 1, MOVED).await, WRITABLE_BYTES, "the copy reads back with the bytes the client wrote");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_multipart_version_uploads_every_part_and_completes_it_in_the_other_pool() {
    let (pools, _) = writable_pools(2, 4);
    let held = write_multipart_into_pool(&pools, 0, MOVED).await;
    assert!(held.is_multipart(), "the completed upload is a multipart object, so its copy is uploaded part by part");
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;

    copy_out_of(&pools, 0, &mut reader, false).await.expect("the parts of the copy are uploaded and the upload is completed");

    let copied = info_in_pool(&pools, 1, MOVED).await;
    assert_eq!(copied.e_tag, held.e_tag, "the completed copy keeps the joined entity tag of the upload it came from");
    assert_eq!(copied.parts.len(), held.parts.len(), "the copy holds as many parts as the version it was read from");
    let mut joined = first_part();
    joined.extend_from_slice(SECOND_PART);
    assert_eq!(read_from_pool(&pools, 1, MOVED).await, joined, "the copy reads back as the joined object of every part");
    assert!(open_uploads(&pools, 1, MOVED).await.is_empty(), "a completed copy leaves no upload open in the pool that took it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_multipart_version_that_keeps_the_checksums_of_its_parts_completes_the_same_object() {
    let (pools, _) = writable_pools(2, 4);
    let held = write_multipart_into_pool(&pools, 0, MOVED).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;

    copy_out_of(&pools, 0, &mut reader, true).await.expect("a decommission keeps the checksums of the parts it uploads");

    let copied = info_in_pool(&pools, 1, MOVED).await;
    assert_eq!(copied.e_tag, held.e_tag, "keeping the checksums of the parts completes the very same object");
    assert_eq!(copied.parts.len(), held.parts.len(), "every part of the moved version is uploaded again in the pool that stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_version_of_a_pool_that_is_not_drained_is_refused_because_the_destination_is_the_source() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, MOVED, WRITABLE_BYTES).await;
    let mut reader = open_source(&pools, 0, MOVED).await;

    let error = copy_out_of(&pools, 0, &mut reader, false).await.unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains(LABEL), "the error names the movement that made it: {message}");
    assert!(message.contains("PutObject()"), "the refusal is the write the movement was making: {message}");
    assert!(find_err::<_, DataMovementOverwriteErr>(&error).is_some(), "the refusal is the data movement refusal: {message}");
    assert!(message.contains("source and destination pool are the same"), "the refusal says that the destination is the pool the version is read from: {message}");
    assert!(!pool_holds(&pools, 1, MOVED).await, "a refused copy writes nothing into the pool that is not the source");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_multipart_copy_of_a_version_of_a_pool_that_is_not_drained_is_refused_before_the_upload_starts() {
    let (pools, _) = writable_pools(2, 4);
    write_multipart_into_pool(&pools, 0, MOVED).await;
    let mut reader = open_source(&pools, 0, MOVED).await;

    let error = copy_out_of(&pools, 0, &mut reader, true).await.unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains(LABEL), "the error names the movement that made it: {message}");
    assert!(message.contains("NewMultipartUpload()"), "the refusal is the upload the movement was starting: {message}");
    assert!(find_err::<_, DataMovementOverwriteErr>(&error).is_some(), "the refusal is the data movement refusal: {message}");
    assert!(message.contains("source and destination pool are the same"), "the refusal says that the destination is the pool the version is read from: {message}");
    assert!(open_uploads(&pools, 0, MOVED).await.is_empty() && open_uploads(&pools, 1, MOVED).await.is_empty(), "a refused multipart copy leaves no upload open in any pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_copy_whose_destination_refuses_a_part_ends_as_a_refused_part() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.part_write_failure = Some(StorageError::DiskFull);
        }
    });
    write_multipart_into_pool(&pools, 0, MOVED).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;

    let error = copy_out_of(&pools, 0, &mut reader, false).await.unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("PutObjectPart()"), "the refusal is the part the movement was uploading: {message}");
    assert!(open_uploads(&pools, 1, MOVED).await.is_empty(), "the upload of a copy whose part was refused is aborted again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_copy_whose_destination_refuses_the_completion_ends_as_a_refused_completion() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.object_write_failure = Some((MOVED.into(), StorageError::DiskFull));
        }
    });
    write_multipart_into_pool(&pools, 0, MOVED).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;

    let error = copy_out_of(&pools, 0, &mut reader, false).await.unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("CompleteMultipartUpload()"), "the refusal is the completion of the copy: {message}");
    assert!(!pool_holds(&pools, 1, MOVED).await, "a refused completion leaves no version of the name in the pool that refused it");
}

/// Whether one named pool holds the name at all.
async fn pool_holds(pools: &ErasureServerPools, pool: usize, object: &str) -> bool {
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, ObjectOptions::default()).await.is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_version_whose_original_size_cannot_be_told_is_refused_before_a_byte_is_read() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, MOVED, WRITABLE_BYTES).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;
    let mut info = reader.obj_info.clone();
    info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2".to_string());
    info.actual_size = None;
    info.parts.clear();
    let ctx = Ctx::background();

    let error = ObjectCopy { pools: &pools, ctx: &ctx, bucket: WRITABLE_BUCKET, source_pool: 0, object_info: &info, label: LABEL, part_checksums: false }.run(&mut reader).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &RequestError::InvalidDecompressedSize), "{error:#}");
    assert!(!pool_holds(&pools, 1, MOVED).await, "nothing was written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_multipart_copy_of_a_version_that_is_gone_from_its_source_is_refused_before_the_upload_starts() {
    let (pools, _) = writable_pools(2, 4);
    write_multipart_into_pool(&pools, 0, MOVED).await;
    drain_a_pool(&pools, 0);
    let mut reader = open_source(&pools, 0, MOVED).await;
    pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, MOVED, ObjectOptions::default()).await.unwrap();

    let error = copy_out_of(&pools, 0, &mut reader, false).await.unwrap_err();

    assert!(is_err_version_not_found(&error) || is_err_object_not_found(&error), "the version the walk read is no longer there: {error:#}");
    assert!(open_uploads(&pools, 1, MOVED).await.is_empty(), "no upload was started");
}
