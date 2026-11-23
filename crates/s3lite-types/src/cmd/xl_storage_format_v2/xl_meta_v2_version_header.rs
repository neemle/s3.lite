use crate::cmd::xl_storage_format_v2::constants::{XL_FLAG_FREE_VERSION, XL_FLAG_USES_DATA_DIR};
use crate::cmd::xl_storage_format_v2::VersionType;
use crate::cmd::xl_storage_format_v2::XlFlags;

//msgp:tuple xlMetaV2VersionHeader
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct XlMetaV2VersionHeader {
    pub version_id: [u8; 16],
    pub mod_time: i64,
    pub signature: [u8; 4],
    pub type_: VersionType,
    pub flags: XlFlags,
    pub ec_n: u8,
    pub ec_m: u8, // Note that these will be 0/0 for non-v2 objects and older xl.meta
}

impl XlMetaV2VersionHeader {
/// matchesNotStrict returns whether x and o have both have non-zero version,
    /// their versions match and their type match.
    /// If they have zero version, modtime must match.
    pub fn matches_not_strict(&self, other: XlMetaV2VersionHeader) -> bool {
        let x = self;
        let mut ok = x.version_id == other.version_id && x.type_ == other.type_ && x.matches_ec(other);
        if x.version_id == [0u8; 16] {
            ok = ok && other.mod_time == x.mod_time;
        }
        ok
    }

pub(crate) fn matches_ec(&self, other: XlMetaV2VersionHeader) -> bool {
        let x = self;
        if x.has_ec() && other.has_ec() {
            return x.ec_n == other.ec_n && x.ec_m == other.ec_m;
        } // if no EC header this is an older object
        true
    }

/// hasEC will return true if the version has erasure coding information.
    pub fn has_ec(&self) -> bool {
        let x = self;
        x.ec_m > 0 && x.ec_n > 0
    }

/// sortsBefore can be used as a tiebreaker for stable sorting/selecting.
    /// Returns false on ties.
    pub fn sorts_before(&self, other: XlMetaV2VersionHeader) -> bool {
        let x = self;
        if *x == other {
            return false;
        }
        // Prefer newest modtime.
        if x.mod_time != other.mod_time {
            return x.mod_time > other.mod_time;
        }

        // The following doesn't make too much sense, but we want sort to be consistent nonetheless.
        // Prefer lower types
        if x.type_ != other.type_ {
            return x.type_ < other.type_;
        }
        // Consistent sort on signature
        let ordering = x.signature[..].cmp(&other.signature[..]);
        if ordering != std::cmp::Ordering::Equal {
            return ordering == std::cmp::Ordering::Greater;
        }
        // On ID mismatch
        let ordering = x.version_id[..].cmp(&other.version_id[..]);
        if ordering != std::cmp::Ordering::Equal {
            return ordering == std::cmp::Ordering::Greater;
        }
        // Flags
        if x.flags != other.flags {
            return x.flags > other.flags;
        }
        false
    }

/// FreeVersion returns true if x represents a free-version, false otherwise.
    pub fn free_version(&self) -> bool {
        let x = self;
        x.flags & XL_FLAG_FREE_VERSION != XlFlags(0)
    }

/// UsesDataDir returns true if this object version uses its data directory for
    /// its contents and false otherwise.
    pub(crate) fn uses_data_dir(&self) -> bool {
        let x = self;
        x.flags & XL_FLAG_USES_DATA_DIR != XlFlags(0)
    }
}
