//! A write that fails at any byte of the document ends the writing with that failure.
use super::*;
use s3s::dto::{CommonPrefix, ETag};
use std::io;
use std::time::SystemTime;

/// Takes `room` bytes and refuses the rest.
struct Limited {
    room: usize,
    taken: Vec<u8>,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.room == 0 {
            return Err(io::Error::other("no room left"));
        }
        let count = bytes.len().min(self.room);
        self.room -= count;
        self.taken.extend_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn holder() -> Owner {
    Owner { id: Some("id-1".to_string()), display_name: Some("name-1".to_string()) }
}

fn version(tag: Option<&str>) -> ObjectVersion {
    ObjectVersion {
        key: Some("kept".to_string()),
        last_modified: Some(Timestamp::from(SystemTime::UNIX_EPOCH)),
        e_tag: tag.map(|tag| ETag::Strong(tag.to_string())),
        size: Some(3),
        owner: Some(holder()),
        storage_class: Some("STANDARD".to_string().into()),
        is_latest: Some(false),
        version_id: Some("v-1".to_string()),
        ..Default::default()
    }
}

fn marker() -> DeleteMarkerEntry {
    DeleteMarkerEntry {
        key: Some("gone".to_string()),
        last_modified: Some(Timestamp::from(SystemTime::UNIX_EPOCH)),
        owner: Some(holder()),
        is_latest: Some(true),
        version_id: Some("v-2".to_string()),
    }
}

/// A listing with every element the document can have.
fn around() -> ListObjectVersionsOutput {
    ListObjectVersionsOutput {
        name: Some("bucket".to_string()),
        prefix: Some("p".to_string()),
        key_marker: Some("k".to_string()),
        next_key_marker: Some("n".to_string()),
        next_version_id_marker: Some("nv".to_string()),
        version_id_marker: Some("vm".to_string()),
        max_keys: Some(10),
        delimiter: Some("/".to_string()),
        is_truncated: Some(true),
        common_prefixes: Some(vec![CommonPrefix { prefix: Some("p/".to_string()) }]),
        encoding_type: Some("url".to_string().into()),
        ..Default::default()
    }
}

/// Writes the listing into `room` bytes: whether it went through, and what was taken.
fn written(listing: &Listing<'_>, room: usize) -> (bool, Vec<u8>) {
    let mut out = Limited { room, taken: Vec::new() };
    let done = listing.serialize(&mut Serializer::new(&mut out)).is_ok();
    (done, out.taken)
}

#[test]
fn a_write_that_fails_at_any_byte_fails_the_document() {
    let (around, tagged, untagged, gone) = (around(), version(Some("abc")), version(None), marker());
    let entries = vec![
        Entry::Version(&tagged),
        Entry::Version(&untagged),
        Entry::Marker(Marker { shown: &gone, size: 0, storage_class: "STANDARD".to_string() }),
    ];
    let listing = Listing { around: &around, entries };
    let (done, whole) = written(&listing, usize::MAX);
    assert!(done, "with room for everything the document is written");
    assert!(whole.ends_with(b"</ListVersionsResult>"), "the document is closed");
    for room in 0..whole.len() {
        let (done, taken) = written(&listing, room);
        assert!(!done, "a document cut after {room} bytes is a failure");
        assert_eq!(taken, whole[..room], "what was taken is the start of the document");
    }
}
