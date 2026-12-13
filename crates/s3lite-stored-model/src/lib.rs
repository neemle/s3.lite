mod error;
mod journal;
mod legacy;
mod merge;
mod object;
mod parts;
mod version;

pub use error::MetadataError;
pub use journal::{InlineData, Journal, Removal, ShardCounts, VersionEntry, VersionFlags};
pub use legacy::{LegacyChecksum, LegacyErasure, LegacyObject, LegacyPart};
pub use merge::MergeRule;
pub use object::{ChecksumAlgorithm, CodingAlgorithm, Erasure, ObjectVersion};
pub use parts::Parts;
pub use version::{
    DataDirId, DataDirectory, DeleteMarker, Entries, Fingerprint, LegacyVersion, UnreadableVersion, Version, VersionId,
    VersionKind,
};

#[cfg(test)]
mod tests;
