use super::TRANSITION;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DeleteMarker, Erasure, ObjectVersion, Parts, Version, VersionId,
};

/// An object version of one part, spread over two data and two parity shards.
pub fn object(id: u8, modified_ns: i64, size: i64) -> ObjectVersion {
    ObjectVersion {
        id: VersionId([id; 16]),
        data_dir: DataDirId([id.wrapping_add(100); 16]),
        erasure: Erasure {
            coding: CodingAlgorithm::ReedSolomon,
            checksum: ChecksumAlgorithm::HighwayStreaming,
            data_shards: 2,
            parity_shards: 2,
            block_size: 1 << 20,
            shard_index: 1,
            distribution: vec![1, 2, 3, 4],
        },
        parts: Parts {
            numbers: vec![1],
            etags: None,
            stored_sizes: vec![size],
            client_sizes: Some(vec![size]),
            indexes: None,
        },
        size,
        modified_ns,
        system: Some(Vec::new()),
        user: Some(Vec::new()),
    }
}

pub fn version(id: u8, modified_ns: i64) -> Version {
    Version::Object(Box::new(object(id, modified_ns, 10)))
}

/// A version whose data has been moved to a tier.
pub fn moved_version(id: u8, modified_ns: i64) -> Version {
    let mut moved = object(id, modified_ns, 10);
    moved.system = Some(vec![(TRANSITION.to_vec(), b"complete".to_vec())]);
    Version::Object(Box::new(moved))
}

pub fn marker(id: u8, modified_ns: i64) -> DeleteMarker {
    DeleteMarker::new(VersionId([id; 16]), modified_ns)
}
