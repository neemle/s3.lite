//! Names, places and the drive format record of a drive, as values no on-disk format owns.

use crate::shards::SetHash;
use crate::version::DataDirId;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DriveId(pub [u8; 16]);

impl DriveId {
    /// The identity that marks a drive slot as offline.
    pub const OFFLINE: Self = Self([0xff; 16]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeploymentId(pub [u8; 16]);

/// How the drive format record says objects are spread over sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distribution {
    SipHashParity,
    SipHash,
    Crc32,
}

impl Distribution {
    pub fn set_hash(self) -> SetHash {
        match self {
            Self::SipHashParity | Self::SipHash => SetHash::SipHash,
            Self::Crc32 => SetHash::Crc32,
        }
    }
}

/// The identity record of one drive: the drives of its pool, set by set, and which of them it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFormat {
    /// Absent only in a record left by the conversion of an older form, which no server can start on.
    pub deployment: Option<DeploymentId>,
    pub this: DriveId,
    pub sets: Vec<Vec<DriveId>>,
    pub distribution: Distribution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrivePosition {
    pub set: usize,
    pub drive: usize,
}

/// The stored spellings that depend on the naming set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNames {
    pub vendor: String,
    pub system_directory: String,
    pub internal_prefix: String,
    pub internal_prefix_capitalised: String,
    pub user_prefix: String,
    pub multipart_checksum_key: String,
    pub multipart_checksum_type_key: String,
}

/// A place of the drive tree that belongs to no bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPlace {
    FormatRecord,
    /// The file a new format record is written to before it is renamed into place.
    FormatStaging([u8; 16]),
    Staging([u8; 16]),
    Trash,
    TrashEntry([u8; 16]),
    OldStagingRoot,
    OldStaging([u8; 16]),
    Multipart,
    Config,
    Buckets,
    BatchJobs,
    PoolState,
    HealProgress,
    PendingRepairs,
}

impl SystemPlace {
    /// The directories a new drive is given.
    pub const NEW_DRIVE: [Self; 4] = [Self::Trash, Self::Multipart, Self::Buckets, Self::Config];
}

/// Where the part files of a version lie inside its object directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartHome {
    DataDirectory(DataDirId),
    /// The data of a converted entry of the oldest form.
    Converted,
    /// The data of an object that still has its record of the oldest form.
    Unconverted,
}

/// A file of an object, upload or staging directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectFile {
    Record,
    OldestRecord,
    /// The previous record, kept in the replaced data directory during an overwrite.
    RecordBackup(DataDirId),
    Part(PartHome, u32),
    /// The record of an uploaded part, beside its part file.
    PartRecord(DataDirId, u32),
}

/// What the name of an entry inside a drive says about it; whether it is a file or a directory is the caller's to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredEntry {
    Record,
    OldestRecord,
    /// A part file, a part record or a record backup: by itself it makes no key.
    DataFile,
    DataDirectory(DataDirId),
    ConvertedData,
    /// A leftover test file of the drive root.
    ProbeFile,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    InvalidVolume,
    InvalidPath,
    NameTooLong,
    InvalidPartNumber,
    InvalidVendorName,
    InvalidSystemDirectory,
    InvalidInternalPrefix,
    ForeignSystemDirectory,
    TwoSystemDirectories,
    CorruptedFormat(&'static str),
    OlderFormat,
    UnknownFormat,
    InconsistentDrive,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::InvalidVolume => "volume not found",
            Self::InvalidPath => "file access denied",
            Self::NameTooLong => "file name too long",
            Self::InvalidPartNumber => "invalid part number",
            Self::InvalidVendorName => "invalid vendor name",
            Self::InvalidSystemDirectory => "invalid system directory name",
            Self::InvalidInternalPrefix => "invalid internal metadata prefix",
            Self::ForeignSystemDirectory => "a drive holds the system directory of another product",
            Self::TwoSystemDirectories => "drives hold two system directories",
            Self::CorruptedFormat(what) => return write!(out, "corrupted format: {what}"),
            Self::OlderFormat => "drive format record of an older form",
            Self::UnknownFormat => "drive format record of an unknown form",
            Self::InconsistentDrive => "inconsistent drive found",
        };
        out.write_str(text)
    }
}

impl std::error::Error for LayoutError {}
