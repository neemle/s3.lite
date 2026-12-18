use std::cmp::Ordering;

use s3lite_stored_model::{ShardCounts, VersionEntry, VersionFlags, VersionKind};

pub(crate) const FREE_VERSION: u8 = 1;
pub(crate) const DATA_ON_DRIVE: u8 = 2;
pub(crate) const INLINE_DATA: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) id: [u8; 16],
    pub(crate) modified_ns: i64,
    pub(crate) fingerprint: [u8; 4],
    pub(crate) kind: u8,
    pub(crate) flags: VersionFlags,
    pub(crate) shards: ShardCounts,
}

pub(crate) fn kind_code(kind: VersionKind) -> u8 {
    match kind {
        VersionKind::Object => 1,
        VersionKind::DeleteMarker => 2,
        VersionKind::Legacy => 3,
    }
}

pub(crate) fn flag_bits(flags: VersionFlags) -> u8 {
    let free = if flags.free_version { FREE_VERSION } else { 0 };
    let data = if flags.data_on_drive { DATA_ON_DRIVE } else { 0 };
    let inline = if flags.inline_data { INLINE_DATA } else { 0 };
    free | data | inline | flags.unknown
}

impl Header {
    pub(crate) fn of(entry: &VersionEntry) -> Self {
        Self {
            id: entry.listed.id.0,
            modified_ns: entry.listed.modified_ns,
            fingerprint: entry.fingerprint,
            kind: kind_code(entry.listed.kind),
            flags: entry.flags,
            shards: entry.shards,
        }
    }

    pub(crate) fn full_order(&self, other: &Self) -> Ordering {
        other
            .modified_ns
            .cmp(&self.modified_ns)
            .then(self.kind.cmp(&other.kind))
            .then(other.fingerprint.cmp(&self.fingerprint))
            .then(other.id.cmp(&self.id))
            .then(flag_bits(other.flags).cmp(&flag_bits(self.flags)))
    }

    pub(crate) fn before(&self, other: &Self) -> bool {
        self.full_order(other) == Ordering::Less
    }

    fn has_counts(&self) -> bool {
        self.shards.data > 0 && self.shards.parity > 0
    }

    pub(crate) fn compatible(&self, other: &Self) -> bool {
        !self.has_counts() || !other.has_counts() || self.shards == other.shards
    }

    pub(crate) fn loosely(&self, other: &Self) -> bool {
        let same = self.id == other.id && self.kind == other.kind && self.compatible(other);
        same && (self.id != [0; 16] || self.modified_ns == other.modified_ns)
    }
}
