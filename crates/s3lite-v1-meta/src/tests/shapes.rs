use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, Version, VersionId};

use super::support::{Pieces, TIME, codec, file, internal, journal, object, pieces, unreadable, wrap};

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

impl Stored {
    fn of(version: Version) -> Self {
        let record = codec().encode(&journal(vec![version])).unwrap();
        let (header, body) = pieces(&record).remove(0);
        Self {
            header,
            body: pairs(&body),
        }
    }

    fn file(&self, body: &Pairs) -> Vec<u8> {
        let entries: Pieces = vec![(self.header.clone(), map_of(body))];
        file(3, 3, &entries)
    }

    fn inner(&self, part: usize, inner: &Pairs) -> Vec<u8> {
        let mut body = self.body.clone();
        body[part].1 = map_of(inner);
        self.file(&body)
    }
}

fn readable(record: &[u8]) -> bool {
    let read = codec().decode(record).unwrap();
    unreadable(&read.versions[0].version).is_none()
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
    [Stored::of(wrap(compressed)), Stored::of(Version::DeleteMarker(removed))]
}

#[test]
fn every_value_of_another_type_is_unreadable() {
    for shape in shapes() {
        let inner = pairs(&shape.body[1].1);
        for at in 0..inner.len() {
            let mut broken = inner.clone();
            broken[at].1 = vec![0xc3];
            assert!(!readable(&shape.inner(1, &broken)), "{:?}", broken[at].0);
        }
        for at in 0..shape.body.len() {
            let mut broken = shape.body.clone();
            broken[at].1 = vec![0xc3];
            assert!(!readable(&shape.file(&broken)), "{:?}", broken[at].0);
        }
    }
}

#[test]
fn nil_is_accepted_only_where_the_format_allows_it() {
    let [shape, marker] = shapes();
    let inner = pairs(&shape.body[1].1);
    let nil_allowed = [&b"PartETags"[..], b"PartASizes", b"MetaSys", b"MetaUsr"];
    for at in 0..inner.len() {
        let mut broken = inner.clone();
        let name = broken[at].0[1..].to_vec();
        broken[at].1 = vec![0xc0];
        let tolerated = nil_allowed.contains(&&name[..]) && name != b"PartASizes";
        assert_eq!(readable(&shape.inner(1, &broken)), tolerated, "{name:?}");
    }
    let mut broken = pairs(&marker.body[1].1);
    broken[2].1 = vec![0xc0];
    assert!(!readable(&marker.inner(1, &broken)));
}

#[test]
fn unknown_keys_are_skipped_and_kept_while_the_entry_is_unchanged() {
    for shape in shapes() {
        let mut inner = pairs(&shape.body[1].1);
        inner.push((b"\xa1x".to_vec(), vec![0x92, 0xc0, 0x80]));
        let mut body = shape.body.clone();
        body[1].1 = map_of(&inner);
        body.push((b"\xa3new".to_vec(), vec![0xc0]));
        let record = shape.file(&body);
        assert!(readable(&record));
        let read = codec().decode(&record).unwrap();
        assert_eq!(codec().encode(&read).unwrap(), record);
        let mut changed = read;
        let again = codec().seal(changed.versions[0].version.clone(), 7).unwrap();
        codec().add(&mut changed, again).unwrap();
        assert_eq!(pieces(&codec().encode(&changed).unwrap())[0].1, map_of(&shape.body));
    }
}

#[test]
fn an_absent_stamp_reads_as_zero() {
    for shape in shapes() {
        let body = shape.body[..2].to_vec();
        let read = codec().decode(&shape.file(&body)).unwrap();
        assert_eq!(read.versions[0].writer_stamp, 0);
        assert_eq!(codec().encode(&read).unwrap(), shape.file(&body));
    }
}

#[test]
fn an_absent_marker_map_stays_absent() {
    let [_, marker] = shapes();
    let inner = pairs(&marker.body[1].1)[..2].to_vec();
    let record = marker.inner(1, &inner);
    let read = codec().decode(&record).unwrap();
    let again = codec().seal(read.versions[0].version.clone(), 7).unwrap();
    assert!(matches!(&again.version, Version::DeleteMarker(found) if found.system.is_none()));
    assert_eq!(codec().encode(&read).unwrap(), record);
}

#[test]
fn an_entry_of_another_type_is_unreadable() {
    let [shape, _] = shapes();
    let inner = pairs(&shape.body[1].1);
    let at = inner.iter().position(|(key, _)| key.ends_with(b"MetaSys")).unwrap();
    for broken_entry in [&b"\x81\xc3\xc4\x00"[..], b"\x81\xa1k\xc3"] {
        let mut broken = inner.clone();
        broken[at].1 = broken_entry.to_vec();
        assert!(!readable(&shape.inner(1, &broken)), "{broken_entry:?}");
    }
}
