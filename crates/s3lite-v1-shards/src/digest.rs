//! The hashes of a whole shard file that metadata of older objects names: one hash over the file.

use crate::bitrot::key;
use digest::DynDigest;
use highway::{HighwayHash, HighwayHasher};
use s3lite_ports::ports::shards::ShardDigest;
use s3lite_stored_model::WholeFileDigest;

enum Running {
    Standard(Box<dyn DynDigest + Send>),
    Highway(HighwayHasher),
}

pub struct Digest {
    which: WholeFileDigest,
    running: Running,
}

impl Digest {
    pub fn new(which: WholeFileDigest) -> Self {
        Self {
            which,
            running: Self::started(which),
        }
    }

    fn started(which: WholeFileDigest) -> Running {
        match which {
            WholeFileDigest::Sha256 => Running::Standard(Box::new(sha2::Sha256::default())),
            WholeFileDigest::Blake2b512 => Running::Standard(Box::new(blake2::Blake2b512::default())),
            WholeFileDigest::HighwayHash256 => Running::Highway(HighwayHasher::new(key())),
        }
    }
}

impl ShardDigest for Digest {
    fn update(&mut self, bytes: &[u8]) {
        match &mut self.running {
            Running::Standard(hash) => hash.update(bytes),
            Running::Highway(hash) => hash.append(bytes),
        }
    }

    fn sum(&self) -> Vec<u8> {
        match &self.running {
            Running::Standard(hash) => hash.box_clone().finalize().to_vec(),
            Running::Highway(hash) => hash
                .clone()
                .finalize256()
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .collect(),
        }
    }

    fn reset(&mut self) {
        self.running = Self::started(self.which);
    }
}

/// The sum of `bytes` under the whole-file digest `which`.
pub fn whole_file_sum(which: WholeFileDigest, bytes: &[u8]) -> Vec<u8> {
    let mut digest = Digest::new(which);
    digest.update(bytes);
    digest.sum()
}
