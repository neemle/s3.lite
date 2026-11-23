//! The erasure vocabulary: bitrot hashes and the verification of a stored stream, the walk options that travel to the
//! other nodes, and the algorithm table.
use crate::codec_check_tests::codec;
use crate::cmd::StorageError;
use anyhow::anyhow;
use crate::reloc::erasure::{
    BLAKE2B512, BitrotAlgorithm, BitrotStreamSpec, HIGHWAY_HASH256, HIGHWAY_HASH256_S,
    HighwayBitrot, SHA256, TIME_SENTINEL1970, WalkDirOptions, bitrot_shard_file_size,
    bitrot_verify, multipart_upload_time,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use digest::DynDigest;
use s3lite_logger::internal::logger;
use std::io::Cursor;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

codec!(
    walk_dir_options,
    WalkDirOptions,
    WalkDirOptions {
        bucket: "bucket".into(),
        base_dir: "dir/".into(),
        recursive: true,
        report_not_found: true,
        filter_prefix: "pre".into(),
        forward_to: "pre/z".into(),
        limit: 100,
        disk_id: "disk".into(),
    }
);

#[test]
fn the_sentinel_time_is_one_nanosecond_after_the_epoch() {
    assert_eq!(TIME_SENTINEL1970.unix_nanos(), 1);
}

// ---- algorithms ----

fn payload_of_panic(panic: Box<dyn std::any::Any + Send>) -> bool {
    panic.downcast_ref::<logger::ErrCriticalT>().is_some()
}

#[test]
fn an_algorithm_that_does_not_exist_fails_critically() {
    let unknown = BitrotAlgorithm(99);
    assert!(payload_of_panic(std::panic::catch_unwind(|| unknown.new()).err().unwrap()));
    assert!(payload_of_panic(std::panic::catch_unwind(|| unknown.string()).err().unwrap()));
}

#[test]
fn every_algorithm_hashes_with_its_own_size_and_block_size() {
    for (algorithm, name, size, block_size) in [
        (SHA256, "sha256", 32, 64),
        (BLAKE2B512, "blake2b", 64, 128),
        (HIGHWAY_HASH256, "highwayhash256", 32, 32),
        (HIGHWAY_HASH256_S, "highwayhash256S", 32, 32),
    ] {
        let mut hash = algorithm.new();
        assert_eq!((hash.size(), hash.block_size()), (size, block_size), "{name}");
        assert_eq!(algorithm.string(), name);
        assert_eq!(algorithm.to_string(), name);
        std::io::Write::write_all(&mut hash, b"abc").unwrap();
        std::io::Write::flush(&mut hash).unwrap();
        let sum = hash.sum(b"prefix");
        assert_eq!(&sum[..6], b"prefix", "the sum is appended to what is given");
        assert_eq!(sum.len(), 6 + size);
        hash.reset();
        assert_ne!(hash.sum(&[]), sum[6..], "a reset hash forgets what it was given");
    }
}

#[test]
fn the_highway_digest_reports_a_wrong_output_size() {
    let mut digest = HighwayBitrot::new();
    digest.update(b"data");
    assert_eq!(digest.output_size(), 32);
    let mut short = [0u8; 16];
    assert!(digest.finalize_into_reset(&mut short).is_err(), "the output is exactly 32 bytes");
    let mut sum = [0u8; 32];
    digest.clone().finalize_into(&mut sum).unwrap();
    assert_eq!(digest.box_clone().output_size(), 32);
    assert_ne!(sum, [0u8; 32]);
    assert!(digest.clone().finalize_into(&mut short).is_err());
    digest.reset();
    let mut empty_sum = [0u8; 32];
    digest.finalize_into_reset(&mut empty_sum).unwrap();
    assert_ne!(empty_sum, sum, "a reset digest hashes nothing");
}

// ---- verification of a stored stream ----

/// A stream that yields `data` and then fails.
struct Failing {
    data: Cursor<Vec<u8>>,
}

impl AsyncRead for Failing {
    fn poll_read(mut self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.data.position() as usize >= self.data.get_ref().len() {
            return Poll::Ready(Err(std::io::Error::other("drive failed")));
        }
        Pin::new(&mut self.data).poll_read(context, buffer)
    }
}

fn spec(algo: BitrotAlgorithm, want_size: i64, part_size: i64, shard_size: i64) -> BitrotStreamSpec {
    BitrotStreamSpec { want_size, part_size, shard_size, algo }
}

fn digest_of(algorithm: BitrotAlgorithm, data: &[u8]) -> Vec<u8> {
    let mut hash = algorithm.new();
    hash.write_from(data).unwrap();
    hash.sum(&[])
}

/// What a streaming-bitrot file holds: the hash of each shard in front of it.
fn streaming_file(data: &[u8], shard_size: usize) -> Vec<u8> {
    let mut file = Vec::new();
    for shard in data.chunks(shard_size) {
        file.extend(digest_of(HIGHWAY_HASH256_S, shard));
        file.extend(shard);
    }
    file
}

fn verify_whole(data: Vec<u8>, want_size: i64, want: &[u8]) -> anyhow::Result<()> {
    s3lite_rt::block_on(bitrot_verify(&mut Cursor::new(data), spec(SHA256, want_size, 0, 0), want))
}

fn verify_streaming(file: Vec<u8>, want_size: i64) -> anyhow::Result<()> {
    s3lite_rt::block_on(bitrot_verify(&mut Cursor::new(file), spec(HIGHWAY_HASH256_S, want_size, 8, 4), &[]))
}

fn is_corrupt(result: anyhow::Result<()>) -> bool {
    result.err().is_some_and(|error| matches!(error.downcast_ref::<StorageError>(), Some(StorageError::FileCorrupt)))
}

#[test]
fn a_whole_file_is_verified_against_one_hash() {
    let data = b"hello bitrot".to_vec();
    let want = digest_of(SHA256, &data);
    verify_whole(data.clone(), data.len() as i64, &want).unwrap();
    assert!(is_corrupt(verify_whole(data.clone(), data.len() as i64, &digest_of(SHA256, b"other"))), "another hash");
    assert!(is_corrupt(verify_whole(data.clone(), data.len() as i64 + 1, &want)), "another size");
    let failing = s3lite_rt::block_on(bitrot_verify(&mut Failing { data: Cursor::new(data.clone()) }, spec(SHA256, data.len() as i64, 0, 0), &want));
    assert!(is_corrupt(failing), "a stream that fails is a corrupt file");
}

#[test]
fn a_streaming_file_is_verified_shard_by_shard() {
    let data = b"abcdefgh";
    let file = streaming_file(data, 4);
    assert_eq!(file.len() as i64, bitrot_shard_file_size(8, 4, HIGHWAY_HASH256_S));
    verify_streaming(file.clone(), file.len() as i64).unwrap();

    assert!(is_corrupt(verify_streaming(file.clone(), file.len() as i64 + 1)), "the size is that of the part and its hashes");

    let mut flipped = file.clone();
    flipped[40] ^= 1;
    assert!(is_corrupt(verify_streaming(flipped, file.len() as i64)), "a byte of the first shard");
    let mut flipped_hash = file.clone();
    flipped_hash[0] ^= 1;
    assert!(is_corrupt(verify_streaming(flipped_hash, file.len() as i64)), "a byte of the first hash");

    let truncated = file[..file.len() - 3].to_vec();
    assert!(verify_streaming(truncated, file.len() as i64).is_err(), "a file that ends early");
    assert!(verify_streaming(file[..10].to_vec(), file.len() as i64).is_err(), "a file that ends inside a hash");

    let mut failing = Failing { data: Cursor::new(file[..34].to_vec()) };
    let result = s3lite_rt::block_on(bitrot_verify(&mut failing, spec(HIGHWAY_HASH256_S, file.len() as i64, 8, 4), &[]));
    assert!(is_corrupt(result), "a drive that fails in the middle of a shard");
}

#[test]
fn a_shorter_last_shard_is_verified_too() {
    let data = b"abcdefghij";
    let file = streaming_file(data, 4);
    let want_size = bitrot_shard_file_size(10, 4, HIGHWAY_HASH256_S);
    assert_eq!(file.len() as i64, want_size);
    s3lite_rt::block_on(bitrot_verify(&mut Cursor::new(file), spec(HIGHWAY_HASH256_S, want_size, 10, 4), &[])).unwrap();
}

#[test]
fn the_creation_time_of_an_upload_needs_a_uuid_in_front_of_it() {
    let uuid = "00000000-0000-0000-0000-000000000001";
    assert_eq!(multipart_upload_time(&format!("{uuid}x1700000000123456789")).unwrap().unix_nanos(), 1_700_000_000_123_456_789);
    assert!(multipart_upload_time(&format!("{}x1700000000123456789", "z".repeat(36))).is_none(), "36 characters that are no uuid");
}
