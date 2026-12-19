//! The verification through the shard format against the verification of the code it replaces, which stays here as the
//! oracle until it is deleted.

use super::*;
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN};
use s3lite_types::reloc::erasure::{BLAKE2B512, BitrotStreamSpec, HIGHWAY_HASH256, SHA256, bitrot_verify, conv_part_err_to_int};
use std::io::Cursor;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::ReadBuf;

/// A file that fails after `after` bytes.
struct Failing {
    data: Cursor<Vec<u8>>,
    after: usize,
}

impl AsyncRead for Failing {
    fn poll_read(mut self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let served = self.data.position() as usize;
        if served >= self.after {
            return Poll::Ready(Err(std::io::Error::other("the drive failed")));
        }
        let room = (self.after - served).min(buffer.remaining());
        let mut chunk = vec![0u8; room];
        let mut limited = ReadBuf::new(&mut chunk);
        let result = Pin::new(&mut self.data).poll_read(context, &mut limited);
        buffer.put_slice(limited.filled());
        result
    }
}

fn framed(data: &[u8], shard_size: i64) -> Vec<u8> {
    let framing = V1Shards.coder(ShardGeometry { data_shards: 1, parity_shards: 0, block_size: shard_size }).unwrap();
    let mut file = Vec::new();
    for shard in data.chunks(shard_size as usize) {
        file.extend_from_slice(&framing.chunk_hash(shard));
        file.extend_from_slice(shard);
    }
    file
}

fn data_of(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at * 7 + 3) as u8).collect()
}

/// What the old and the new verification make of one file, as the codes of a part check.
async fn both(file: &[u8], part_size: i64, shard_size: i64, algo: BitrotAlgorithm, sum: &[u8]) -> (i32, i32) {
    let spec = BitrotStreamSpec { want_size: file.len() as i64, part_size, shard_size, algo };
    let old = bitrot_verify(&mut Cursor::new(file.to_vec()), spec, sum).await;
    let new = verify_stream(&mut Cursor::new(file.to_vec()), file.len() as i64, &BitrotSpec { part_size, algo, sum, shard_size }).await;
    (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()))
}

async fn agree(file: &[u8], part_size: i64, shard_size: i64, algo: BitrotAlgorithm, sum: &[u8], code: i32, what: &str) {
    assert_eq!(both(file, part_size, shard_size, algo, sum).await, (code, code), "{what}");
}

#[tokio::test]
async fn a_streaming_file_is_verified_as_the_code_it_replaces_verifies_it() {
    for shard_size in [1i64, 3, 4, 8] {
        for length in [0usize, 1, 3, 4, 5, 8, 9, 25] {
            let part = data_of(length);
            let file = framed(&part, shard_size);
            let size = length as i64;
            agree(&file, size, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_SUCCESS, "whole").await;

            for at in 0..file.len() {
                let mut damaged = file.clone();
                damaged[at] ^= 0x40;
                agree(&damaged, size, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_FILE_CORRUPT, &format!("{shard_size} {length} damaged {at}")).await;
            }
            if !file.is_empty() {
                agree(&file[..file.len() - 1], size, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_FILE_CORRUPT, "truncated").await;
            }
            let mut longer = file.clone();
            longer.push(0);
            agree(&longer, size, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_FILE_CORRUPT, "extended").await;
            agree(&file, size + 1, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_FILE_CORRUPT, "a part longer than the file holds").await;
            agree(&file, size - 1, shard_size, HIGHWAY_HASH256_S, &[], CHECK_PART_FILE_CORRUPT, "a part shorter than the file holds").await;
        }
    }
}

#[tokio::test]
async fn a_streaming_file_of_a_layout_the_shard_format_refuses_is_corrupt() {
    let file = framed(&data_of(8), 4);
    for shard_size in [0i64, -1] {
        let spec = BitrotSpec { part_size: 8, algo: HIGHWAY_HASH256_S, sum: &[], shard_size };
        let verified = verify_stream(&mut Cursor::new(file.clone()), file.len() as i64, &spec).await;
        assert_eq!(conv_part_err_to_int(verified.as_ref().err()), CHECK_PART_FILE_CORRUPT, "{shard_size}");
    }
    let spec = BitrotSpec { part_size: -1, algo: HIGHWAY_HASH256_S, sum: &[], shard_size: 4 };
    let verified = verify_stream(&mut Cursor::new(file.clone()), file.len() as i64, &spec).await;
    assert_eq!(conv_part_err_to_int(verified.as_ref().err()), CHECK_PART_FILE_CORRUPT, "a part of no length");
}

#[tokio::test]
async fn a_streaming_file_that_cannot_be_read_is_reported_as_the_old_code_reports_it() {
    let file = framed(&data_of(10), 4);
    let spec = || BitrotSpec { part_size: 10, algo: HIGHWAY_HASH256_S, sum: &[], shard_size: 4 };
    // within a hash, within a shard, between a shard and the next hash, within the next shard
    for after in [5usize, 34, 36, 70] {
        let failing = || Failing { data: Cursor::new(file.clone()), after };
        let old = bitrot_verify(&mut failing(), BitrotStreamSpec { want_size: file.len() as i64, part_size: 10, shard_size: 4, algo: HIGHWAY_HASH256_S }, &[]).await;
        let new = verify_stream(&mut failing(), file.len() as i64, &spec()).await;
        let (old, new) = (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()));
        assert_eq!(old, new, "{after}");
        assert_ne!(new, CHECK_PART_SUCCESS, "{after}");
    }
    let mut failing = Failing { data: Cursor::new(file.clone()), after: 5 };
    let error = verify_stream(&mut failing, file.len() as i64, &spec()).await.unwrap_err();
    assert_eq!(conv_part_err_to_int(Some(&error)), CHECK_PART_UNKNOWN, "a hash that cannot be read is no bitrot of the part");
    let mut failing = Failing { data: Cursor::new(file.clone()), after: 34 };
    let error = verify_stream(&mut failing, file.len() as i64, &spec()).await.unwrap_err();
    assert_eq!(conv_part_err_to_int(Some(&error)), CHECK_PART_FILE_CORRUPT, "a shard that cannot be read is");
}

fn old_sum(algo: BitrotAlgorithm, data: &[u8]) -> Vec<u8> {
    let mut hash = algo.new();
    let _ = hash.write_from(data);
    hash.sum(&[])
}

#[tokio::test]
async fn a_whole_file_is_verified_as_the_code_it_replaces_verifies_it() {
    for algo in [SHA256, BLAKE2B512, HIGHWAY_HASH256] {
        for length in [0usize, 1, 31, 32 * 1024, 32 * 1024 + 1, 100_000] {
            let data = data_of(length);
            let sum = old_sum(algo, &data);
            let (old, new) = both(&data, 0, 0, algo, &sum).await;
            assert_eq!((old, new), (CHECK_PART_SUCCESS, CHECK_PART_SUCCESS), "{algo} {length}");

            let mut wrong = sum.clone();
            wrong[0] ^= 1;
            agree(&data, 0, 0, algo, &wrong, CHECK_PART_FILE_CORRUPT, "another sum").await;
            agree(&data, 0, 0, algo, &[], CHECK_PART_FILE_CORRUPT, "no sum").await;
            if length > 0 {
                let mut damaged = data.clone();
                damaged[length / 2] ^= 1;
                agree(&damaged, 0, 0, algo, &sum, CHECK_PART_FILE_CORRUPT, "a damaged byte").await;
            }
            // the size the file is expected to have is not the size it has
            let spec = BitrotStreamSpec { want_size: length as i64 + 1, part_size: 0, shard_size: 0, algo };
            let old = bitrot_verify(&mut Cursor::new(data.clone()), spec, &sum).await;
            let new = verify_stream(&mut Cursor::new(data.clone()), length as i64 + 1, &BitrotSpec { part_size: 0, algo, sum: &sum, shard_size: 0 }).await;
            assert_eq!((conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err())), (CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_CORRUPT));

            let failing = || Failing { data: Cursor::new(data.clone()), after: length / 2 };
            let spec = BitrotStreamSpec { want_size: length as i64, part_size: 0, shard_size: 0, algo };
            let old = bitrot_verify(&mut failing(), spec, &sum).await;
            let new = verify_stream(&mut failing(), length as i64, &BitrotSpec { part_size: 0, algo, sum: &sum, shard_size: 0 }).await;
            let (old, new) = (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()));
            assert_eq!(old, new, "{algo} {length} failing");
            assert_eq!(new, CHECK_PART_FILE_CORRUPT, "{algo} {length} failing");
        }
    }
}

#[tokio::test]
async fn a_number_that_is_no_algorithm_is_an_error_instead_of_a_panic() {
    let spec = BitrotSpec { part_size: 0, algo: BitrotAlgorithm(99), sum: &[], shard_size: 0 };
    let error = verify_stream(&mut Cursor::new(vec![1u8]), 1, &spec).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::BitrotHashAlgoInvalid));
}
