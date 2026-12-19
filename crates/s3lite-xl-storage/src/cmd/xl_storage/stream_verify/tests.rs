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

/// A file that is interrupted once, as soon as `at` bytes were read, and serves all of its bytes otherwise.
struct InterruptedOnce {
    data: Cursor<Vec<u8>>,
    at: usize,
    fired: bool,
}

impl AsyncRead for InterruptedOnce {
    fn poll_read(mut self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if !self.fired && self.data.position() as usize >= self.at {
            self.fired = true;
            return Poll::Ready(Err(std::io::ErrorKind::Interrupted.into()));
        }
        Pin::new(&mut self.data).poll_read(context, buffer)
    }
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

/// A file of zeros that fails after `after` bytes and remembers the largest room it was asked to fill at once.
struct Probing {
    served: usize,
    after: usize,
    largest: usize,
}

impl AsyncRead for Probing {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        self.largest = self.largest.max(buffer.remaining());
        if self.served >= self.after {
            return Poll::Ready(Err(std::io::Error::other("the drive failed")));
        }
        let room = (self.after - self.served).min(buffer.remaining());
        buffer.put_slice(&vec![0u8; room]);
        self.served += room;
        Poll::Ready(Ok(()))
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

/// One file the old and the new verification are asked about.
struct Case<'a> {
    file: &'a [u8],
    part_size: i64,
    shard_size: i64,
    algo: BitrotAlgorithm,
    sum: &'a [u8],
}

impl Case<'_> {
    /// What the old and the new verification make of the file, as the codes of a part check.
    async fn both(&self) -> (i32, i32) {
        let spec = BitrotStreamSpec { want_size: self.file.len() as i64, part_size: self.part_size, shard_size: self.shard_size, algo: self.algo };
        let old = bitrot_verify(&mut Cursor::new(self.file.to_vec()), spec, self.sum).await;
        let spec = BitrotSpec { part_size: self.part_size, algo: self.algo, sum: self.sum, shard_size: self.shard_size };
        let new = verify_stream(&mut Cursor::new(self.file.to_vec()), self.file.len() as i64, &spec).await;
        (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()))
    }

    async fn agree(&self, code: i32, what: &str) {
        assert_eq!(self.both().await, (code, code), "{what}");
    }
}

fn streaming<'a>(file: &'a [u8], part_size: i64, shard_size: i64) -> Case<'a> {
    Case { file, part_size, shard_size, algo: HIGHWAY_HASH256_S, sum: &[] }
}

async fn check_streaming_file(shard_size: i64, length: usize) {
    let part = data_of(length);
    let file = framed(&part, shard_size);
    let size = length as i64;
    streaming(&file, size, shard_size).agree(CHECK_PART_SUCCESS, "whole").await;

    for at in 0..file.len() {
        let mut damaged = file.clone();
        damaged[at] ^= 0x40;
        streaming(&damaged, size, shard_size).agree(CHECK_PART_FILE_CORRUPT, &format!("{shard_size} {length} damaged {at}")).await;
    }
    if !file.is_empty() {
        streaming(&file[..file.len() - 1], size, shard_size).agree(CHECK_PART_FILE_CORRUPT, "truncated").await;
    }
    let mut longer = file.clone();
    longer.push(0);
    streaming(&longer, size, shard_size).agree(CHECK_PART_FILE_CORRUPT, "extended").await;
    streaming(&file, size + 1, shard_size).agree(CHECK_PART_FILE_CORRUPT, "a part longer than the file holds").await;
    streaming(&file, size - 1, shard_size).agree(CHECK_PART_FILE_CORRUPT, "a part shorter than the file holds").await;
}

#[tokio::test]
async fn a_streaming_file_is_verified_as_the_code_it_replaces_verifies_it() {
    let layouts = [1i64, 3, 4, 8].into_iter().flat_map(|shard_size| [0usize, 1, 3, 4, 5, 8, 9, 25].map(move |length| (shard_size, length)));
    for (shard_size, length) in layouts {
        check_streaming_file(shard_size, length).await;
    }
}

#[tokio::test]
async fn a_streaming_file_of_a_layout_the_shard_format_refuses_is_corrupt() {
    let file = framed(&data_of(8), 4);
    for (part_size, shard_size) in [(8, 0), (8, -1), (-1, 4)] {
        let spec = BitrotSpec { part_size, algo: HIGHWAY_HASH256_S, sum: &[], shard_size };
        let verified = verify_stream(&mut Cursor::new(file.clone()), file.len() as i64, &spec).await;
        assert_eq!(conv_part_err_to_int(verified.as_ref().err()), CHECK_PART_FILE_CORRUPT, "{part_size} {shard_size}");
    }
}

// What the old and the new verification make of a file that fails after `after` bytes.
async fn codes_of_a_failing_stream(file: &[u8], after: usize) -> (i32, i32) {
    let failing = || Failing { data: Cursor::new(file.to_vec()), after };
    let stream = BitrotStreamSpec { want_size: file.len() as i64, part_size: 10, shard_size: 4, algo: HIGHWAY_HASH256_S };
    let old = bitrot_verify(&mut failing(), stream, &[]).await;
    let spec = BitrotSpec { part_size: 10, algo: HIGHWAY_HASH256_S, sum: &[], shard_size: 4 };
    let new = verify_stream(&mut failing(), file.len() as i64, &spec).await;
    (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()))
}

#[tokio::test]
async fn a_streaming_file_that_cannot_be_read_is_reported_as_the_old_code_reports_it() {
    let file = framed(&data_of(10), 4);
    let mut seen = Vec::new();
    // within a hash, within a shard, between a shard and the next hash, within the next shard
    for after in [5usize, 34, 36, 70] {
        seen.push((after, codes_of_a_failing_stream(&file, after).await));
    }
    // a hash that cannot be read is no bitrot of the part, a shard that cannot be read is
    let unknown = (CHECK_PART_UNKNOWN, CHECK_PART_UNKNOWN);
    let corrupt = (CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_CORRUPT);
    assert_eq!(seen, [(5, unknown), (34, corrupt), (36, unknown), (70, corrupt)]);
}

// A read of a shard that a signal interrupts is not read again: the shard is bitrot, as it was for the old verifier.
#[tokio::test]
async fn a_shard_read_that_is_interrupted_is_bitrot_of_the_shard() {
    let file = framed(&data_of(10), 4);
    let stream = || BitrotStreamSpec { want_size: file.len() as i64, part_size: 10, shard_size: 4, algo: HIGHWAY_HASH256_S };
    let spec = BitrotSpec { part_size: 10, algo: HIGHWAY_HASH256_S, sum: &[], shard_size: 4 };
    // in front of the bytes of the first shard, in front of those of the last
    for at in [32usize, 68] {
        let interrupted = || InterruptedOnce { data: Cursor::new(file.clone()), at, fired: false };
        let old = bitrot_verify(&mut interrupted(), stream(), &[]).await;
        let new = verify_stream(&mut interrupted(), file.len() as i64, &spec).await;
        let codes = (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()));
        assert_eq!(codes, (CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_CORRUPT), "interrupted at {at}");
    }
}

#[tokio::test]
async fn a_shard_the_metadata_makes_huge_is_not_held_in_memory() {
    // one shard of a mebibyte: a file of the size the metadata names, which fails half way through the shard
    let shard_size = 1i64 << 20;
    let size = shard_size + HASH_LENGTH as i64;
    let spec = BitrotSpec { part_size: shard_size, algo: HIGHWAY_HASH256_S, sum: &[], shard_size };
    let mut file = Probing { served: 0, after: size as usize / 2, largest: 0 };
    let verified = verify_stream(&mut file, size, &spec).await;
    assert_eq!(conv_part_err_to_int(verified.as_ref().err()), CHECK_PART_FILE_CORRUPT);
    assert!(file.largest <= BUFFER_LENGTH, "the file was asked to fill {} bytes at once", file.largest);
}

fn old_sum(algo: BitrotAlgorithm, data: &[u8]) -> Vec<u8> {
    let mut hash = algo.new();
    let _ = hash.write_from(data);
    hash.sum(&[])
}

fn whole<'a>(file: &'a [u8], algo: BitrotAlgorithm, sum: &'a [u8]) -> Case<'a> {
    Case { file, part_size: 0, shard_size: 0, algo, sum }
}

async fn check_whole_file(algo: BitrotAlgorithm, length: usize) {
    let data = data_of(length);
    let sum = old_sum(algo, &data);
    whole(&data, algo, &sum).agree(CHECK_PART_SUCCESS, "whole").await;

    let mut wrong = sum.clone();
    wrong[0] ^= 1;
    whole(&data, algo, &wrong).agree(CHECK_PART_FILE_CORRUPT, "another sum").await;
    whole(&data, algo, &[]).agree(CHECK_PART_FILE_CORRUPT, "no sum").await;
    if length > 0 {
        let mut damaged = data.clone();
        damaged[length / 2] ^= 1;
        whole(&damaged, algo, &sum).agree(CHECK_PART_FILE_CORRUPT, "a damaged byte").await;
    }
    let corrupt = (CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_CORRUPT);
    assert_eq!(codes_of_a_wrong_size(&data, algo, &sum).await, corrupt, "{algo} {length} wrong size");
    assert_eq!(codes_of_a_failing_whole_file(&data, algo, &sum).await, corrupt, "{algo} {length} failing");
}

// What the old and the new verification make of a file that is expected to have another size than it has.
async fn codes_of_a_wrong_size(data: &[u8], algo: BitrotAlgorithm, sum: &[u8]) -> (i32, i32) {
    let length = data.len() as i64;
    let stream = BitrotStreamSpec { want_size: length + 1, part_size: 0, shard_size: 0, algo };
    let old = bitrot_verify(&mut Cursor::new(data.to_vec()), stream, sum).await;
    let spec = BitrotSpec { part_size: 0, algo, sum, shard_size: 0 };
    let new = verify_stream(&mut Cursor::new(data.to_vec()), length + 1, &spec).await;
    (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()))
}

// What the old and the new verification make of a file that fails half way.
async fn codes_of_a_failing_whole_file(data: &[u8], algo: BitrotAlgorithm, sum: &[u8]) -> (i32, i32) {
    let length = data.len() as i64;
    let failing = || Failing { data: Cursor::new(data.to_vec()), after: data.len() / 2 };
    let stream = BitrotStreamSpec { want_size: length, part_size: 0, shard_size: 0, algo };
    let old = bitrot_verify(&mut failing(), stream, sum).await;
    let spec = BitrotSpec { part_size: 0, algo, sum, shard_size: 0 };
    let new = verify_stream(&mut failing(), length, &spec).await;
    (conv_part_err_to_int(old.as_ref().err()), conv_part_err_to_int(new.as_ref().err()))
}

#[tokio::test]
async fn a_whole_file_is_verified_as_the_code_it_replaces_verifies_it() {
    let files = [SHA256, BLAKE2B512, HIGHWAY_HASH256].into_iter().flat_map(|algo| [0usize, 1, 31, 32 * 1024, 32 * 1024 + 1, 100_000].map(move |length| (algo, length)));
    for (algo, length) in files {
        check_whole_file(algo, length).await;
    }
}

#[tokio::test]
async fn a_number_that_is_no_algorithm_is_an_error_instead_of_a_panic() {
    let spec = BitrotSpec { part_size: 0, algo: BitrotAlgorithm(99), sum: &[], shard_size: 0 };
    let error = verify_stream(&mut Cursor::new(vec![1u8]), 1, &spec).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::BitrotHashAlgoInvalid));
}
