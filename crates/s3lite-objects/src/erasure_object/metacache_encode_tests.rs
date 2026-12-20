//! The inline metacache write of a set: the shards its encode makes, and the answer of a write
//! that was cancelled after its last block was encoded.
use crate::erasure_object::metacache_write::MetacacheWrite;
use crate::internal::hash;
use crate::restore_generation_tests::{erasure_set, missing_version};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::Arc;

// The body of a metacache block, in the reader shape a put hands to the encode.
fn body(bytes: &[u8]) -> PutObjReader {
    let ctx = Ctx::background();
    let reader = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(bytes.to_vec())))),
        hash::Options { size: bytes.len() as i64, actual_size: bytes.len() as i64, ..Default::default() },
    )
    .unwrap();
    PutObjReader { reader: Some(Arc::new(reader)), raw_reader: None, checksum_reader: None, seal_md5_fn: None }
}

// A two plus two inline metacache write of one small block.
fn write_on<'set>(set: &'set ErasureObjects, key: &'set str) -> MetacacheWrite<'set> {
    let file_info = new_file_info(&path_join(&[set.sys().meta(), key]), 2, 2);
    MetacacheWrite { objects: set, key, erasure: set.pooled_erasure(&file_info).unwrap(), block_size: file_info.erasure.block_size, write_quorum: 3 }
}

#[tokio::test]
async fn an_inline_metacache_encode_holds_one_shard_per_online_drive() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let mut reader = body(b"quantity,price\n");

    let encoding = write_on(&set, "part.1").encode(&Ctx::background(), &mut reader, &set.get_disks()).await.unwrap();

    assert_eq!(encoding.size, 15, "the whole body was encoded");
    assert_eq!(encoding.shards.iter().flatten().count(), 4, "every online drive got a shard");
}

#[tokio::test]
async fn a_metacache_write_cancelled_after_its_blocks_were_encoded_reports_the_cancellation() {
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = (0..4).map(|_| missing_version()).collect();
    let set = erasure_set(disks.clone());
    let mut reader = body(b"quantity,price\n");
    let cancelled = Ctx::background();
    cancelled.cancel();

    let outcome = write_on(&set, "part.1").encode(&cancelled, &mut reader, &disks).await;
    let error = match outcome {
        Ok(_) => panic!("a cancelled write must not hand out shards"),
        Err(error) => error,
    };

    assert!(s3lite_ctx::is_canceled(&error), "the shards of a cancelled write are not offered for commit: {error:#}");
}

// What the shard files take of the body is laid out before anything is written: a length no shard file can have stops the
// write there.
#[tokio::test]
async fn an_inline_metacache_encode_of_a_length_no_shard_file_can_have_fails_before_any_write() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let source = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"data".to_vec())))),
        hash::Options { size: -2, actual_size: -2, ..Default::default() },
    )
    .unwrap();
    let mut reader = PutObjReader { reader: Some(Arc::new(source)), raw_reader: None, checksum_reader: None, seal_md5_fn: None };

    let outcome = write_on(&set, "part.1").encode(&Ctx::background(), &mut reader, &set.get_disks()).await;

    assert!(outcome.is_err());
}
