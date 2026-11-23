//! Where a ranged read of a compressed object starts: which part, which compression block, which encrypted package.
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::hub_ports::HostPorts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::CompressedStart;
use s3lite_types::cmd::ObjectInfo;
use s3lite_service_core::cmd::SSEDARE_PACKAGE_BLOCK_SIZE;
use s3lite_service_core::cmd::SSEDARE_PACKAGE_META_SIZE;
use crate::new_s2_compress_stream;
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::ObjectPartInfo;

fn config() -> HostPorts<'static> {
    Box::leak(Box::new(AppState::new())).host_ports()
}

fn part(size: i64, actual_size: i64, index: Vec<u8>) -> ObjectPartInfo {
    ObjectPartInfo { size, actual_size, index, ..Default::default() }
}

fn object_of(parts: Vec<ObjectPartInfo>) -> ObjectInfo {
    ObjectInfo { parts, ..Default::default() }
}

fn encrypted(mut object: ObjectInfo) -> ObjectInfo {
    object.user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed".to_string());
    object
}

/// The S2 stream of 9 MiB of text and the stored index of its blocks.
async fn indexed_stream() -> (i64, Vec<u8>) {
    let data: Vec<u8> = (0..(9 << 20)).map(|position: usize| b"the quick brown fox "[position % 20] ^ u8::try_from((position / 4096) % 3).unwrap()).collect();
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(data.clone())), data.len() as i64, false);
    let stored = s3lite_rt::io::read_all(&mut stream.reader).await.expect("compressed");
    let index = (stream.index)();
    assert!(!index.is_empty());
    (stored.len() as i64, index)
}

#[tokio::test]
async fn an_offset_in_a_later_part_skips_the_stored_bytes_of_the_parts_before() {
    let object = object_of(vec![part(100, 400, Vec::new()), part(50, 200, Vec::new())]);
    let start = CompressedStart::locate(config(), &object, 450, None).await;
    assert_eq!((start.first_part_index, start.compressed_offset, start.part_skip), (1, 100, 50));
    let first = CompressedStart::locate(config(), &object, 10, None).await;
    assert_eq!((first.first_part_index, first.compressed_offset, first.part_skip), (0, 0, 10));
    let beginning = CompressedStart::locate(config(), &object, 0, None).await;
    assert_eq!((beginning.compressed_offset, beginning.part_skip), (0, 0));
}

#[tokio::test]
async fn an_object_without_parts_is_read_from_its_beginning() {
    let start = CompressedStart::locate(config(), &object_of(Vec::new()), 77, None).await;
    assert_eq!((start.first_part_index, start.compressed_offset, start.part_skip), (0, 0, 77));
}

#[tokio::test]
async fn the_index_of_a_part_moves_the_start_to_the_block_that_holds_the_offset() {
    let (stored, index) = indexed_stream().await;
    let actual = 9 << 20;
    let object = object_of(vec![part(stored, actual, index)]);
    let deep = CompressedStart::locate(config(), &object, actual - 100, None).await;
    assert!(deep.compressed_offset > 0 && deep.part_skip < actual - 100 && deep.part_skip >= 0, "{} {}", deep.compressed_offset, deep.part_skip);
    let early = CompressedStart::locate(config(), &object, 10, None).await;
    assert_eq!((early.compressed_offset, early.part_skip), (10, 10), "the first block follows the 10 bytes of the stream header");
}

#[tokio::test]
async fn a_part_index_that_cannot_be_read_leaves_the_start_at_the_part() {
    let object = object_of(vec![part(1000, 5000, b"not an index".to_vec())]);
    let start = CompressedStart::locate(config(), &object, 4000, None).await;
    assert_eq!((start.compressed_offset, start.part_skip), (0, 4000));
}

#[tokio::test]
async fn an_encrypted_part_index_gives_the_package_and_the_bytes_to_skip_in_it() {
    let (stored, index) = indexed_stream().await;
    let actual = 9 << 20;
    let object = encrypted(object_of(vec![part(stored, actual, index)]));
    let start = CompressedStart::locate(config(), &object, actual - 100, None).await;
    assert!(start.compressed_offset > 0 || start.sequence_number > 0 || start.decrypt_skip > 0);
    assert!(start.decrypt_skip < SSEDARE_PACKAGE_BLOCK_SIZE);
    assert_eq!(start.compressed_offset % (SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE), 0);
}

#[tokio::test]
async fn an_encrypted_part_index_that_cannot_be_opened_leaves_the_start_at_the_part() {
    let (stored, index) = indexed_stream().await;
    let actual = 9 << 20;
    let object = encrypted(object_of(vec![part(stored, actual, index)]));
    let without_key = ::http::HeaderMap::new();
    let start = CompressedStart::locate(config(), &object, actual - 100, Some(&without_key)).await;
    assert_eq!((start.compressed_offset, start.part_skip, start.decrypt_skip), (0, actual - 100, 0));
}

#[tokio::test]
async fn an_encrypted_part_index_that_is_no_index_leaves_the_start_at_the_part() {
    let object = encrypted(object_of(vec![part(1000, 5000, b"not an index".to_vec())]));
    let start = CompressedStart::locate(config(), &object, 4000, None).await;
    assert_eq!((start.compressed_offset, start.part_skip, start.decrypt_skip, start.sequence_number), (0, 4000, 0, 0));
}
