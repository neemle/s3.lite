//! The behaviour of `FileInfo` and `ErasureInfo`: part bookkeeping, validity, quorums, the conversion to an `ObjectInfo`,
//! the markers kept in the metadata (tier free version, healing, data movement) and the storage REST parameters.

mod part_version;
mod version_its;

use part_version::{erasure, metadata, moment, part};
