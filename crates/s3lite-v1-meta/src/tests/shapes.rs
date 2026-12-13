use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, MetadataError, Version, VersionId};

use super::support::{TIME, codec, container, internal, journal, object, wrap};

type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

fn item(rest: &[u8]) -> (&[u8], &[u8]) {
    let after = msgp::skip(rest).unwrap();
    (&rest[..rest.len() - after.len()], after)
}

fn pairs(map: &[u8]) -> Pairs {
    let (count, mut rest) = msgp::read_map_header_bytes(map).unwrap();
    let mut read = Vec::new();
    for _ in 0..count {
        let (key, after_key) = item(rest);
        let (value, after) = item(after_key);
        read.push((key.to_vec(), value.to_vec()));
        rest = after;
    }
    read
}

fn map_of(entries: &Pairs) -> Vec<u8> {
    let head = msgp::append_map_header(Vec::new(), entries.len() as u32);
    entries
        .iter()
        .fold(head, |out, (key, value)| [out, key.clone(), value.clone()].concat())
}

struct Stored {
    header: Vec<u8>,
    body: Pairs,
}

fn stored(version: Version) -> Stored {
    let record = codec().encode(&journal(vec![version])).unwrap();
    let block = &record[13..record.len() - 5];
    let (header, rest) = msgp::read_bytes_zc(&block[3..]).unwrap();
    let (body, _) = msgp::read_bytes_zc(rest).unwrap();
    Stored {
        header: header.to_vec(),
        body: pairs(body),
    }
}

impl Stored {
    fn read_with(&self, part: usize, inner: &Pairs) -> Result<(), MetadataError> {
        let mut body = self.body.clone();
        body[part].1 = map_of(inner);
        self.read(&body)
    }

    fn read(&self, body: &Pairs) -> Result<(), MetadataError> {
        let head = msgp::append_bytes(vec![3, 3, 1], &self.header);
        let block = msgp::append_bytes(head, &map_of(body));
        codec().decode(&container(&block, &[])).map(|_| ())
    }
}

fn shapes() -> [Stored; 2] {
    let mut compressed = object(1, TIME);
    compressed.system = Some(vec![internal("compression", "s2")]);
    compressed.parts.indexes = Some(vec![vec![9, 9]]);
    let system = Some(vec![internal("replica-status", "REPLICA")]);
    let removed = DeleteMarker {
        id: VersionId([2; 16]),
        modified_ns: TIME,
        system,
    };
    [stored(wrap(compressed)), stored(Version::DeleteMarker(removed))]
}

#[test]
fn every_value_of_another_type_is_refused() {
    for shape in shapes() {
        let inner = pairs(&shape.body[1].1);
        for at in 0..inner.len() {
            let mut broken = inner.clone();
            broken[at].1 = vec![0xc3];
            assert!(shape.read_with(1, &broken).is_err(), "{:?}", broken[at].0);
        }
        for at in 0..shape.body.len() {
            let mut broken = shape.body.clone();
            broken[at].1 = vec![0xc3];
            assert!(shape.read(&broken).is_err(), "{:?}", broken[at].0);
        }
    }
}

#[test]
fn every_absent_key_of_an_object_is_refused() {
    let [shape, _] = shapes();
    let inner = pairs(&shape.body[1].1);
    for at in 0..inner.len() {
        let mut broken = inner.clone();
        let (key, _) = broken.remove(at);
        let read = shape.read_with(1, &broken);
        if key.ends_with(b"PartIdx") {
            assert_eq!(read, Ok(()));
        } else {
            assert_eq!(read, Err(MetadataError::Corrupt("missing key")), "{key:?}");
        }
    }
}

#[test]
fn a_body_without_a_key_is_refused() {
    for shape in shapes() {
        for at in 0..shape.body.len() {
            let mut broken = shape.body.clone();
            let (key, _) = broken.remove(at);
            assert_eq!(
                shape.read(&broken),
                Err(MetadataError::Corrupt("missing key")),
                "{key:?}"
            );
        }
    }
}

#[test]
fn an_entry_of_another_type_is_refused() {
    let [shape, _] = shapes();
    let inner = pairs(&shape.body[1].1);
    let at = inner.iter().position(|(key, _)| key.ends_with(b"MetaSys")).unwrap();
    for broken_entry in [&b"\x81\xc3\xc4\x00"[..], b"\x81\xa1k\xc3"] {
        let mut broken = inner.clone();
        broken[at].1 = broken_entry.to_vec();
        assert!(shape.read_with(1, &broken).is_err(), "{broken_entry:?}");
    }
}
