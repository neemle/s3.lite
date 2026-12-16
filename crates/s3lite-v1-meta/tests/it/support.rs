use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DeleteMarker, Entries, Erasure, Journal, MetadataError,
    ObjectVersion, Parts, Version, VersionEntry, VersionId,
};

use s3lite_v1_meta::{V1MetadataFormat, V1Naming};

pub const PREFIX: &str = "x-s3lite-internal-";
pub const TIME: i64 = 1_700_000_000_000_000_000;

pub const NOW: i64 = 1_800_000_000_000_000_000;

pub fn now() -> i64 {
    NOW
}

pub fn codec() -> V1MetadataFormat {
    V1MetadataFormat::new(V1Naming::new(PREFIX, vec![other_prefix()]), 1000, now)
}

pub fn writing(record: &[u8]) -> V1MetadataFormat {
    let lowered = record.to_ascii_lowercase();
    let other = other_prefix();
    if !lowered.windows(other.len()).any(|window| window == other.as_bytes()) {
        return codec();
    }
    V1MetadataFormat::new(V1Naming::new(other, vec![PREFIX.to_string()]), 1000, now)
}

pub fn other_prefix() -> String {
    let profile = include_str!("../../../../tests/fixtures/vendor_compat.txt");
    format!("x-{}-internal-", profile.lines().next().unwrap().trim())
}

pub fn pair(key: &str, value: &str) -> (Vec<u8>, Vec<u8>) {
    (key.as_bytes().to_vec(), value.as_bytes().to_vec())
}

pub fn internal(name: &str, value: &str) -> (Vec<u8>, Vec<u8>) {
    pair(&format!("{PREFIX}{name}"), value)
}

pub fn erasure() -> Erasure {
    Erasure {
        coding: CodingAlgorithm::ReedSolomon,
        checksum: ChecksumAlgorithm::HighwayStreaming,
        data_shards: 2,
        parity_shards: 2,
        block_size: 1_048_576,
        shard_index: 1,
        distribution: vec![1, 2, 3, 4],
    }
}

pub fn one_part(size: i64) -> Parts {
    Parts {
        numbers: vec![1],
        etags: None,
        stored_sizes: vec![size],
        client_sizes: Some(vec![size]),
        indexes: None,
    }
}

pub fn object(id: u8, modified_ns: i64) -> ObjectVersion {
    ObjectVersion {
        id: VersionId([id; 16]),
        data_dir: DataDirId([id.wrapping_add(100); 16]),
        erasure: erasure(),
        parts: one_part(1000),
        size: 1000,
        modified_ns,
        system: Some(Entries::new()),
        user: Some(vec![pair("etag", "abc")]),
    }
}

pub fn marker(id: u8, modified_ns: i64) -> Version {
    Version::DeleteMarker(DeleteMarker {
        id: VersionId([id; 16]),
        modified_ns,
        system: None,
    })
}

pub fn wrap(object: ObjectVersion) -> Version {
    Version::Object(Box::new(object))
}

pub fn sealed(version: Version) -> VersionEntry {
    codec().seal(version, 7).unwrap()
}

pub fn journal(versions: Vec<Version>) -> Journal {
    Journal {
        versions: versions.into_iter().map(sealed).collect(),
        ..Journal::default()
    }
}

pub fn from_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.trim().bytes().collect();
    let digit = |byte: u8| (byte as char).to_digit(16).unwrap() as u8;
    digits.chunks(2).map(|two| digit(two[0]) << 4 | digit(two[1])).collect()
}

pub fn container(block: &[u8], trailer: &[u8]) -> Vec<u8> {
    let length = (block.len() as u32).to_be_bytes();
    let crc = (xxhash_rust::xxh64::xxh64(block, 0) as u32).to_be_bytes();
    [&b"XL2 \x01\x00\x03\x00\xc6"[..], &length, block, &[0xce], &crc, trailer].concat()
}

pub fn reason(record: &[u8]) -> MetadataError {
    match codec().decode(record) {
        Err(error) => error,
        Ok(journal) => journal
            .versions
            .iter()
            .find_map(|entry| unreadable(&entry.version))
            .unwrap(),
    }
}

pub fn unreadable(version: &Version) -> Option<MetadataError> {
    match version {
        Version::Unreadable(found) => Some(found.reason.clone()),
        _ => None,
    }
}

pub type Pieces = Vec<(Vec<u8>, Vec<u8>)>;

pub fn pieces(record: &[u8]) -> Pieces {
    let (length, rest) = (u32::from_be_bytes(record[9..13].try_into().unwrap()), &record[13..]);
    let block = &rest[..length as usize];
    let (count, mut rest) = s3lite_msgp::read_int64_bytes(&block[2..]).unwrap();
    let mut found = Vec::new();
    for _ in 0..count {
        let (header, after_header) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        let (body, after) = s3lite_msgp::read_bytes_zc(after_header).unwrap();
        found.push((header.to_vec(), body.to_vec()));
        rest = after;
    }
    found
}

pub fn file(header_version: u8, metadata_version: u8, entries: &Pieces) -> Vec<u8> {
    let head = vec![header_version, metadata_version, entries.len() as u8];
    let block = entries.iter().fold(head, |block, (header, body)| {
        s3lite_msgp::append_bytes(s3lite_msgp::append_bytes(block, header), body)
    });
    container(&block, &[])
}
