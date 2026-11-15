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

// magic HH-256 key as HH-256 hash of the first 100 decimals of π as utf-8 string with a zero key.
pub static magicHighwayHash256Key: &[u8] = b"\x4b\xe7\x34\xfa\x8e\x23\x8a\xcd\x26\x3e\x83\xe6\xbb\x96\x85\x52\x04\x0f\x93\x5d\xa3\x9f\x44\x14\x97\xe0\x9d\x13\x22\xde\x36\xa0";

/// HighwayHash-256 keyed with `magicHighwayHash256Key`; the sum is the four little endian u64 words
/// (the on-disk bitrot contract, pinned by `bitrotSelfTest`).
#[derive(Clone)]
struct HighwayBitrot {
    h: highway::HighwayHasher,
}

impl HighwayBitrot {
    fn new() -> Self {
        let mut words = [0u64; 4];
        for (w, chunk) in words.iter_mut().zip(magicHighwayHash256Key.chunks_exact(8)) {
            *w = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        HighwayBitrot { h: highway::HighwayHasher::new(highway::Key(words)) }
    }
}

impl DynDigest for HighwayBitrot {
    fn update(&mut self, data: &[u8]) {
        highway::HighwayHash::append(&mut self.h, data);
    }
    fn finalize_into(self, buf: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        let mut me = self;
        me.finalize_into_reset(buf)
    }
    fn finalize_into_reset(&mut self, out: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        if out.len() != 32 {
            return Err(digest::InvalidBufferSize);
        }
        for (chunk, w) in out.chunks_exact_mut(8).zip(highway::HighwayHash::finalize256(self.h.clone())) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
        *self = HighwayBitrot::new();
        Ok(())
    }
    fn reset(&mut self) {
        *self = HighwayBitrot::new();
    }
    fn output_size(&self) -> usize {
        32
    }
    fn box_clone(&self) -> Box<dyn DynDigest> {
        Box::new(self.clone())
    }
}

/// BitrotHash is the streaming checksum of one bitrot algorithm. `Sum` leaves the running state untouched; the
/// block size is only needed by the bitrot self test.
pub struct BitrotHash {
    digest: Box<dyn DynDigest + Send>,
    blockSize: usize,
}

impl BitrotHash {
    fn new(digest: Box<dyn DynDigest + Send>, blockSize: usize) -> Self {
        BitrotHash { digest, blockSize }
    }

    /// Write adds more data to the running hash. It never fails.
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.digest.update(p);
        Ok(p.len())
    }

    /// Sum appends the current hash to b and returns the resulting slice.
    pub fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&self.digest.box_clone().finalize());
        out
    }

    pub fn Reset(&mut self) {
        self.digest.reset();
    }

    pub fn Size(&self) -> usize {
        self.digest.output_size()
    }

    pub fn BlockSize(&self) -> usize {
        self.blockSize
    }
}

// The hash is an io.Writer, so it can be the destination of io::Copy.
#[async_trait::async_trait]
impl io::Writer for BitrotHash {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        BitrotHash::Write(self, p)
    }
}

pub static bitrotAlgorithms: Lazy<HashMap<BitrotAlgorithm, &'static str>> = Lazy::new(|| {
    let mut m = HashMap::new();
    m.insert(SHA256, "sha256");
    m.insert(BLAKE2b512, "blake2b");
    m.insert(HighwayHash256, "highwayhash256");
    m.insert(HighwayHash256S, "highwayhash256S");
    m
});

impl BitrotAlgorithm {
    // New returns a new hash.Hash calculating the given bitrot algorithm.
    pub fn New(&self) -> BitrotHash {
        let a = *self;
        if a == SHA256 {
            BitrotHash::new(Box::new(sha2::Sha256::default()), 64)
        } else if a == BLAKE2b512 {
            BitrotHash::new(Box::new(blake2::Blake2b512::default()), 128)
        } else if a == HighwayHash256 {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else if a == HighwayHash256S {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else {
            logger::CriticalIf(&GlobalContext, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
            unreachable!() // Go returns nil here
        }
    }

    // Available reports whether the given algorithm is available.
    pub fn Available(&self) -> bool {
        bitrotAlgorithms.contains_key(self)
    }

    // String returns the string identifier for a given bitrot algorithm.
    // If the algorithm is not supported String panics.
    pub fn String(&self) -> String {
        match bitrotAlgorithms.get(self) {
            Some(name) => name.to_string(),
            None => {
                logger::CriticalIf(&GlobalContext, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
                String::new()
            }
        }
    }
}

impl std::fmt::Display for BitrotAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// NewBitrotVerifier returns a new BitrotVerifier implementing the given algorithm.
pub fn NewBitrotVerifier(algorithm: BitrotAlgorithm, checksum: Vec<u8>) -> BitrotVerifier {
    BitrotVerifier { algorithm: algorithm, sum: checksum }
}

// BitrotVerifier can be used to verify protected data.
#[derive(Clone, Debug, Default)]
pub struct BitrotVerifier {
    pub algorithm: BitrotAlgorithm,
    pub sum: Vec<u8>,
}

// BitrotAlgorithmFromString returns a bitrot algorithm from the given string representation.
// It returns 0 if the string representation does not match any supported algorithm.
// The zero value of a bitrot algorithm is never supported.
pub fn BitrotAlgorithmFromString(s: &str) -> BitrotAlgorithm {
    let a = BitrotAlgorithm::default();
    for (alg, name) in bitrotAlgorithms.iter() {
        if *name == s {
            return *alg;
        }
    }
    a
}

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
                errs[i] = Some(errDiskNotFound.clone().into());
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
                return Err(errFileCorrupt.clone().into());
            }
        }
        if h.Sum(&[]) != want {
            return Err(errFileCorrupt.clone().into());
        }
        return Ok(());
    }

    let mut h = algo.New();
    let mut hashBuf = vec![0u8; h.Size()];
    let mut left = wantSize;

    // Calculate the size of the bitrot file and compare
    // it with the actual file size.
    if left != bitrotShardFileSize(partSize, shardSize, algo) {
        return Err(errFileCorrupt.clone().into());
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
                    return Err(errFileCorrupt.clone().into());
                }
            };

            left -= read;
            if h.Sum(&[]) != hashBuf[..n] {
                return Err(errFileCorrupt.clone().into());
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
