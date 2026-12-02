//! The multipart upload of a node whose drives are all in memory: the upload a client starts, the
//! parts it uploads, the listing of those parts, the completion that joins them and the abort that
//! removes them — and the answer an upload no pool knows gives.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_errkit::find as find_err;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_types::{
    cmd::{CompletePart, InvalidUploadID},
    reloc::api_shapes::MAX_PARTS_LIST,
};

use tokio::io::AsyncReadExt;

pub(crate) const MULTIPART_OBJECT: &str = "archive/big.bin";
/// A completion applies the S3 part rule: every part but the last is at least 5 MiB, so the
/// upload these tests complete has a first part of exactly that size and a small last part.
pub(crate) const FIRST_PART_LEN: usize = 5 * 1024 * 1024;
pub(crate) const FIRST_PART: &[u8] = b"the first part of a large object";
pub(crate) const SECOND_PART: &[u8] = b"and its second part";
/// A parts listing that asks for every part one upload can hold. A zero here is a real request
/// meaning "list nothing", not "no limit".
const ALL_PARTS: PartsPage = PartsPage { part_number_marker: 0, max_parts: MAX_PARTS_LIST as i32 };
/// A well-formed upload ID of the form the server issues, which no pool was ever asked to start.
const UNKNOWN_UPLOAD: &str =
    "MGYwZTBkMGMtMGIwYS00OTA4LTg3MDYtMDUwNDAzMDIwMTAweDE3MDAwMDAwMDAwMDAwMDAwMDA";

/// The bytes of a part large enough that a completion accepts it as a non-final part.
fn first_part() -> Vec<u8> {
    (0..FIRST_PART_LEN).map(|index| (index % 251) as u8).collect()
}

async fn start_upload(pools: &ErasureServerPools, object: &'static str) -> String {
    let ctx = Ctx::background();
    pools
        .new_multipart_upload(&ctx, WRITABLE_BUCKET, object, ObjectOptions::default())
        .await
        .unwrap()
        .upload_id
}

async fn upload_part(
    pools: &ErasureServerPools,
    object: &'static str,
    upload_id: &str,
    part_id: i32,
    bytes: &[u8],
) -> CompletePart {
    let ctx = Ctx::background();
    let mut reader = body_of(bytes);
    let part = pools
        .put_object_part(
            &ctx,
            PartRef { upload: UploadRef::new(WRITABLE_BUCKET, object, upload_id), part_id },
            &mut reader,
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(part.part_number, part_id);
    assert_eq!(part.size, bytes.len() as i64);
    assert_eq!(part.actual_size, bytes.len() as i64);
    assert!(!part.e_tag.is_empty(), "an uploaded part answers with its entity tag");
    CompletePart { part_number: part.part_number, e_tag: part.e_tag, size: part.size, ..Default::default() }
}

async fn read_object(pools: &ErasureServerPools, object: &str) -> Vec<u8> {
    let ctx = Ctx::background();
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools
        .get_object_n_info(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), request, ObjectOptions::default())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completed_multipart_upload_reads_back_as_the_object_of_all_its_parts() {
    let (pools, _) = writable_pools(1, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    assert!(!upload_id.is_empty(), "an initiated upload answers with an id");

    let first = first_part();
    let parts = vec![
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, &first).await,
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await,
    ];

    let ctx = Ctx::background();
    let completed = pools
        .complete_multipart_upload(
            &ctx,
            UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id),
            parts,
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(completed.name, MULTIPART_OBJECT);
    assert_eq!(completed.bucket, WRITABLE_BUCKET);
    assert_eq!(completed.size, (first.len() + SECOND_PART.len()) as i64);

    let mut joined = first;
    joined.extend_from_slice(SECOND_PART);
    assert_eq!(read_object(&pools, MULTIPART_OBJECT).await, joined);

    // The completed upload is gone: its id names nothing any more.
    let gone = pools
        .get_multipart_info(&ctx, UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id), ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&gone).is_some(), "{gone:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_refuses_a_part_smaller_than_the_minimum_for_a_non_final_part() {
    let (pools, _) = writable_pools(1, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    let parts = vec![
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, FIRST_PART).await,
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await,
    ];

    let ctx = Ctx::background();
    let refused = pools
        .complete_multipart_upload(
            &ctx,
            UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id),
            parts,
            ObjectOptions::default(),
        )
        .await
        .unwrap_err();
    assert!(find_err::<_, s3lite_types::cmd::PartTooSmall>(&refused).is_some(), "{refused:#}");

    // The refusal leaves the upload alone: the same parts complete once the client
    // sends the first part at the size the rule asks for.
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    let first = first_part();
    let parts = vec![
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, &first).await,
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await,
    ];
    let completed = pools
        .complete_multipart_upload(
            &ctx,
            UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id),
            parts,
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(completed.size, (first.len() + SECOND_PART.len()) as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_parts_of_an_upload_are_listed_in_the_order_they_were_uploaded() {
    let (pools, _) = writable_pools(1, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, FIRST_PART).await;
    upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await;

    let ctx = Ctx::background();
    let upload = UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id);
    let listed = pools.list_object_parts(&ctx, upload, ALL_PARTS, ObjectOptions::default()).await.unwrap();
    assert_eq!(listed.bucket, WRITABLE_BUCKET);
    assert_eq!(listed.object, MULTIPART_OBJECT);
    assert_eq!(listed.upload_id, upload_id);
    assert_eq!(listed.parts.len(), 2);
    assert_eq!(listed.parts[0].part_number, 1);
    assert_eq!(listed.parts[0].size, FIRST_PART.len() as i64);
    assert_eq!(listed.parts[1].part_number, 2);
    assert_eq!(listed.parts[1].size, SECOND_PART.len() as i64);

    let info = pools.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap();
    assert_eq!(info.bucket, WRITABLE_BUCKET);
    assert_eq!(info.object, MULTIPART_OBJECT);
    assert_eq!(info.upload_id, upload_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parts_listing_that_stops_at_a_page_answers_with_the_next_marker() {
    let (pools, _) = writable_pools(1, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, FIRST_PART).await;
    upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await;

    let ctx = Ctx::background();
    let upload = UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id);
    let page = pools
        .list_object_parts(&ctx, upload, PartsPage { part_number_marker: 0, max_parts: 1 }, ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(page.parts.len(), 1);
    assert!(page.is_truncated, "a page smaller than the upload truncates the listing");
    assert_eq!(page.next_part_number_marker, 1);

    let rest = pools
        .list_object_parts(
            &ctx,
            upload,
            PartsPage { part_number_marker: page.next_part_number_marker, max_parts: 1 },
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(rest.parts.len(), 1);
    assert_eq!(rest.parts[0].part_number, 2);
    assert!(!rest.is_truncated);

    // A page of zero parts is what a client asking for nothing receives: not an error,
    // and not the whole upload.
    let none = pools
        .list_object_parts(&ctx, upload, PartsPage { part_number_marker: 0, max_parts: 0 }, ObjectOptions::default())
        .await
        .unwrap();
    assert!(none.parts.is_empty());
    assert_eq!(none.upload_id, upload_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_aborted_upload_leaves_no_parts_and_no_info_behind() {
    let (pools, _) = writable_pools(1, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, FIRST_PART).await;

    let ctx = Ctx::background();
    let upload = UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id);
    pools.abort_multipart_upload(&ctx, upload, ObjectOptions::default()).await.unwrap();

    let gone = pools.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&gone).is_some(), "{gone:#}");

    // The name the upload was started for never became an object.
    let missing = pools.get_object_info(&ctx, WRITABLE_BUCKET, MULTIPART_OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "{missing:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_id_no_pool_holds_is_refused_by_every_call_that_needs_it() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let upload = UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, UNKNOWN_UPLOAD);

    let api: &ErasureServerPools = &pools;
    let mut reader = body_of(FIRST_PART);
    let part = api
        .put_object_part(&ctx, PartRef { upload, part_id: 1 }, &mut reader, ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&part).is_some(), "{part:#}");

    let info = pools.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&info).is_some(), "{info:#}");

    let listed = pools.list_object_parts(&ctx, upload, ALL_PARTS, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&listed).is_some(), "{listed:#}");

    let aborted = pools.abort_multipart_upload(&ctx, upload, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&aborted).is_some(), "{aborted:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_of_one_pool_is_found_by_the_pool_that_holds_it() {
    let (pools, _) = writable_pools(2, 4);
    let upload_id = start_upload(&pools, MULTIPART_OBJECT).await;
    let first = first_part();
    let parts = vec![
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 1, &first).await,
        upload_part(&pools, MULTIPART_OBJECT, &upload_id, 2, SECOND_PART).await,
    ];

    let ctx = Ctx::background();
    let upload = UploadRef::new(WRITABLE_BUCKET, MULTIPART_OBJECT, &upload_id);
    let listed = pools.list_object_parts(&ctx, upload, ALL_PARTS, ObjectOptions::default()).await.unwrap();
    assert_eq!(listed.parts.len(), 2, "the parts of an upload live in one pool only");

    let completed = pools.complete_multipart_upload(&ctx, upload, parts, ObjectOptions::default()).await.unwrap();
    assert_eq!(completed.size, (first.len() + SECOND_PART.len()) as i64);
    let mut joined = first;
    joined.extend_from_slice(SECOND_PART);
    assert_eq!(read_object(&pools, MULTIPART_OBJECT).await, joined);
}
