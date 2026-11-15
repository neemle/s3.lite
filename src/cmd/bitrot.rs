//! PORT OF go-src/cmd/bitrot.go (255 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use digest::DynDigest;
use crate::vendor::io;
use crate::internal::hash::sha256;
use crate::internal::ioutil as xioutil;
use crate::internal::logger;

pub use s3lite_types::reloc::erasure::{bitrotAlgorithms, magicHighwayHash256Key, BitrotAlgorithmFromString, BitrotHash, BitrotVerifier, NewBitrotVerifier};


pub fn newBitrotWriter(disk: Arc<dyn StorageAPI>, origvolume: &str, volume: &str, filePath: &str, length: i64, algo: BitrotAlgorithm, shardSize: i64) -> Box<dyn io::Writer> {
    if algo == HighwayHash256S {
        return Box::new(newStreamingBitrotWriter(disk, origvolume, volume, filePath, length, algo, shardSize));
    }
    Box::new(newWholeBitrotWriter(disk, volume, filePath, algo, shardSize))
}

pub fn newBitrotReader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, bucket: &str, filePath: &str, tillOffset: i64, algo: BitrotAlgorithm, sum: Vec<u8>, shardSize: i64) -> Box<dyn io::ReaderAt> {
    if algo == HighwayHash256S {
        return Box::new(newStreamingBitrotReader(disk, data, bucket, filePath, tillOffset, algo, shardSize));
    }
    Box::new(newWholeBitrotReader(disk, bucket, filePath, algo, tillOffset, sum))
}

// Close all the readers.
pub async fn closeBitrotReaders(rs: &mut [Option<Box<dyn io::ReaderAt>>]) {
    for r in rs.iter_mut() {
        if let Some(r) = r {
            if let Some(br) = r.as_closer() {
                let _ = br.Close().await; // Go ignores the returned error
            }
        }
    }
}

// Close all the writers.
pub async fn closeBitrotWriters(ws: &mut [Option<Box<dyn io::Writer>>]) -> Vec<Option<Error>> {
    let mut errs: Vec<Option<Error>> = Vec::with_capacity(ws.len());
    for _ in 0..ws.len() {
        errs.push(None);
    }
    for (i, w) in ws.iter_mut().enumerate() {
        let w = match w {
            None => {
                errs[i] = Some(StorageError::DiskNotFound.into());
                continue;
            }
            Some(w) => w,
        };
        if let Some(bw) = w.as_closer() {
            errs[i] = bw.Close().await.err();
        } else {
            errs[i] = None;
        }
    }
    errs
}

// Returns hash sum for whole-bitrot, nil for streaming-bitrot.
pub fn bitrotWriterSum(w: &mut dyn io::Writer) -> Option<Vec<u8>> {
    if let Some(bw) = w.as_any_mut().downcast_mut::<wholeBitrotWriter>() {
        return Some(bw.Hash.Sum(&[]));
    }
    None
}

// Returns the size of the file with bitrot protection
pub fn bitrotShardFileSize(size: i64, shardSize: i64, algo: BitrotAlgorithm) -> i64 {
    if algo != HighwayHash256S {
        return size;
    }
    ceilFrac(size, shardSize) * (algo.New().Size() as i64) + size
}

// bitrotVerify a single stream of data.
pub async fn bitrotVerify(r: &mut dyn io::Reader, wantSize: i64, partSize: i64, algo: BitrotAlgorithm, want: &[u8], mut shardSize: i64) -> Result<()> {
    if algo != HighwayHash256S {
        let mut h = algo.New();
        match io::Copy(&mut h, r).await {
            Ok(n) if n == wantSize => {}
            _ => {
                // Premature failure in reading the object, file is corrupt.
                return Err(StorageError::FileCorrupt.into());
            }
        }
        if h.Sum(&[]) != want {
            return Err(StorageError::FileCorrupt.into());
        }
        return Ok(());
    }

    let mut h = algo.New();
    let mut hashBuf = vec![0u8; h.Size()];
    let mut left = wantSize;

    // Calculate the size of the bitrot file and compare
    // it with the actual file size.
    if left != bitrotShardFileSize(partSize, shardSize, algo) {
        return Err(StorageError::FileCorrupt.into());
    }

    let mut bufp = xioutil::ODirectPoolSmall.Get();
    // defer xioutil.ODirectPoolSmall.Put(bufp)
    let res = async {
        while left > 0 {
            // Read expected hash...
            h.Reset();
            let n = match io::ReadFull(r, &mut hashBuf).await {
                Ok(n) => n,
                Err(err) => {
                    // Read's failed for object with right size, file is corrupt.
                    return Err(err);
                }
            };
            // Subtract hash length..
            left -= n as i64;
            if left < shardSize {
                shardSize = left;
            }

            let read = match io::CopyBuffer(&mut h, &mut io::LimitReader(&mut *r, shardSize), &mut *bufp).await {
                Ok(read) => read,
                Err(_) => {
                    // Read's failed for object with right size, at different offsets.
                    return Err(StorageError::FileCorrupt.into());
                }
            };

            left -= read;
            if h.Sum(&[]) != hashBuf[..n] {
                return Err(StorageError::FileCorrupt.into());
            }
        }
        Ok(())
    }
    .await;
    xioutil::ODirectPoolSmall.Put(bufp);
    res
}

// bitrotSelfTest performs a self-test to ensure that bitrot
// algorithms compute correct checksums. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// bitrotSelfTest tries to catch any issue in the bitrot implementation
// early instead of silently corrupting data.
pub fn bitrotSelfTest() {
    let mut checksums: HashMap<BitrotAlgorithm, &'static str> = HashMap::new();
    checksums.insert(SHA256, "a7677ff19e0182e4d52e3a3db727804abc82a5818749336369552e54b838b004");
    checksums.insert(BLAKE2b512, "e519b7d84b1c3c917985f544773a35cf265dcab10948be3550320d156bab612124a5ae2ae5a8c73c0eea360f68b0e28136f26e858756dbfe7375a7389f26c669");
    checksums.insert(HighwayHash256, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    checksums.insert(HighwayHash256S, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313");
    for algorithm in bitrotAlgorithms.keys() {
        let algorithm = *algorithm;
        if !algorithm.Available() {
            continue;
        }

        let checksum = match hex::decode(checksums[&algorithm]) {
            Ok(c) => c,
            Err(err) => {
                logger::Fatal(errSelfTestFailure.clone_err(), format!("bitrot: failed to decode {} checksum {} for selftest: {}", algorithm, checksums[&algorithm], err), &[]);
                return;
            }
        };
        let mut hash = algorithm.New();
        let mut msg: Vec<u8> = Vec::with_capacity(hash.Size() * hash.BlockSize());
        let mut sum: Vec<u8> = Vec::with_capacity(hash.Size());
        let mut i = 0;
        while i < hash.Size() * hash.BlockSize() {
            let _ = hash.Write(&msg); // Go ignores the returned error
            sum = hash.Sum(&sum[..0]);
            msg.extend_from_slice(&sum);
            hash.Reset();
            i += hash.Size();
        }
        if sum != checksum {
            logger::Fatal(errSelfTestFailure.clone_err(), format!("bitrot: {} selftest checksum mismatch: got {} - want {}", algorithm, hex::encode(&sum), hex::encode(&checksum)), &[]);
        }
    }
}
