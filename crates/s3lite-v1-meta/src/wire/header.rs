use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, ShardCounts, Version, VersionEntry, VersionFlags};

use super::cursor::Cursor;
use crate::body;

const FIELDS: u32 = 7;
const FREE_VERSION: u8 = 1;
const DATA_ON_DRIVE: u8 = 2;
const INLINE_DATA: u8 = 4;

pub(super) struct Header {
    pub(super) id: [u8; 16],
    pub(super) modified_ns: i64,
    pub(super) fingerprint: [u8; 4],
    pub(super) kind: u8,
    pub(super) flags: VersionFlags,
    pub(super) shards: ShardCounts,
}

fn shards_of(version: &Version) -> ShardCounts {
    match version {
        Version::Object(object) => ShardCounts {
            parity: object.erasure.parity_shards,
            data: object.erasure.data_shards,
        },
        Version::DeleteMarker(_) | Version::Legacy(_) | Version::Unreadable(_) => ShardCounts::default(),
    }
}

fn flags_of(bits: u8) -> Result<VersionFlags, MetadataError> {
    if bits & !(FREE_VERSION | DATA_ON_DRIVE | INLINE_DATA) != 0 {
        return Err(MetadataError::Corrupt("flags"));
    }
    Ok(VersionFlags {
        free_version: bits & FREE_VERSION != 0,
        data_on_drive: bits & DATA_ON_DRIVE != 0,
        inline_data: bits & INLINE_DATA != 0,
    })
}

fn bits_of(flags: VersionFlags) -> u8 {
    let free = if flags.free_version { FREE_VERSION } else { 0 };
    let data = if flags.data_on_drive { DATA_ON_DRIVE } else { 0 };
    let inline = if flags.inline_data { INLINE_DATA } else { 0 };
    free | data | inline
}

impl Header {
    pub(super) fn decode(record: &[u8]) -> Result<Self, MetadataError> {
        let mut cursor = Cursor::new(record);
        match cursor.array()? {
            FIELDS => {}
            count if count < FIELDS => return Err(MetadataError::OlderForm),
            _ => return Err(MetadataError::NewerForm),
        }
        let header = Self {
            id: cursor.fixed()?,
            modified_ns: cursor.int()?,
            fingerprint: cursor.fixed()?,
            kind: cursor.byte()?,
            flags: flags_of(cursor.byte()?)?,
            shards: ShardCounts {
                parity: cursor.byte()?,
                data: cursor.byte()?,
            },
        };
        cursor.finish()?;
        Ok(header)
    }

    pub(super) fn matches(&self, version: &Version) -> Result<(), MetadataError> {
        let agrees = self.kind == body::kind_of(version)
            && self.id == version.id().0
            && self.modified_ns == version.modified_ns()
            && self.shards == shards_of(version);
        if agrees {
            Ok(())
        } else {
            Err(MetadataError::Corrupt("header"))
        }
    }
}

pub(super) fn encode(entry: &VersionEntry) -> Vec<u8> {
    let version = &entry.version;
    let ShardCounts { parity, data } = entry.shards;
    let out = msgp::append_array_header(Vec::new(), FIELDS);
    let out = msgp::append_bytes(out, &version.id().0);
    let out = msgp::append_int64(out, version.modified_ns());
    let out = msgp::append_bytes(out, &entry.fingerprint);
    let out = msgp::append_uint8(out, body::kind_of(version));
    let out = msgp::append_uint8(out, bits_of(entry.flags));
    msgp::append_uint8(msgp::append_uint8(out, parity), data)
}
