mod error;
mod journal;
mod object;
mod parts;
mod version;

pub use error::MetadataError;
pub use journal::{InlineData, Journal, Removal, VersionEntry, VersionFlags};
pub use object::{ChecksumAlgorithm, CodingAlgorithm, Erasure, ObjectVersion};
pub use parts::Parts;
pub use version::{DataDirId, DeleteMarker, Entries, Fingerprint, LegacyVersion, Version, VersionId};

#[cfg(test)]
mod tests;
