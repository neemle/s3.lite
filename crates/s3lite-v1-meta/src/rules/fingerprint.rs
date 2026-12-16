use s3lite_stored_model::{DeleteMarker, LegacyVersion, ObjectVersion, Version};
use xxhash_rust::xxh3::xxh3_64;
use xxhash_rust::xxh64::xxh64;

use crate::body;

pub(crate) const TEXT_SEED: u64 = 0xc2b4_0bba_c11a_7295;
pub(crate) const BINARY_SEED: u64 = 0x1bbc_7e1d_de65_4743;
const KEY_MIX: u64 = 0x4ee3_bbaf_7ab2_506b;
const VALUE_MIX: u64 = 0x8da4_c8da_6619_4257;

pub(crate) fn entries_digest(seed: u64, entries: Option<&Vec<(Vec<u8>, Vec<u8>)>>) -> u64 {
    entries.into_iter().flatten().fold(seed, |digest, (key, value)| {
        digest ^ (xxh3_64(key) ^ KEY_MIX).wrapping_add(xxh3_64(value) ^ VALUE_MIX)
    })
}

pub(crate) fn folded(digest: u64) -> [u8; 4] {
    ((digest ^ (digest >> 32)) as u32).to_le_bytes()
}

fn shared_between_drives(object: &ObjectVersion) -> ObjectVersion {
    let mut shared = object.clone();
    shared.erasure.shard_index = 0;
    shared.parts.etags = shared
        .parts
        .etags
        .filter(|etags| etags.iter().any(|etag| !etag.is_empty()));
    shared.parts.client_sizes = shared.parts.client_sizes.filter(|sizes| !sizes.is_empty());
    shared.system = None;
    shared.user = None;
    shared
}

fn object(object: &ObjectVersion) -> [u8; 4] {
    let user = entries_digest(TEXT_SEED, object.user.as_ref());
    let entries = user ^ entries_digest(BINARY_SEED, object.system.as_ref());
    let encoded = body::object::append(Vec::new(), &shared_between_drives(object));
    folded(entries ^ xxh64(&encoded, 0))
}

fn marker(marker: &DeleteMarker) -> [u8; 4] {
    let entries = entries_digest(BINARY_SEED, marker.system.as_ref());
    let bare = DeleteMarker {
        system: None,
        ..marker.clone()
    };
    folded(entries ^ xxh64(&body::append_marker(Vec::new(), &bare), 0))
}

fn legacy(legacy: &LegacyVersion) -> [u8; 4] {
    let entries = entries_digest(TEXT_SEED, Some(&legacy.object.meta));
    folded(entries ^ xxh64(&body::legacy::shared(&legacy.body), 0))
}

pub(super) fn of(version: &Version) -> [u8; 4] {
    match version {
        Version::Object(found) => object(found),
        Version::DeleteMarker(found) => marker(found),
        Version::Legacy(found) => legacy(found),
        Version::Unreadable(_) => *b"err\0",
    }
}
