//! The small helpers of the rebalance administration: the reader a rebalance streams a source object through, and the
//! order the versions of an object are moved in.
use super::{RebalanceError, RebalanceSrcReader, VersionsSorter};
use crate::*;
use s3lite_time::Timestamp;

fn source(body: &[u8]) -> GetObjectReader {
    GetObjectReader {
        reader: Box::new(std::io::Cursor::new(body.to_vec())),
        obj_info: ObjectInfo::default(),
        clean_up_fns: Vec::new(),
        once: std::sync::Once::new(),
    }
}

#[test]
fn the_reader_of_a_rebalance_source_stops_at_the_limit_it_was_given() {
    let mut object = source(b"the bytes");
    let mut limited = RebalanceSrcReader::new(&mut object, 4);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 4, "a read never crosses the limit");
    assert_eq!(&buffer[..4], b"the ");
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 0, "the limit is spent, so the reader is at its end");
}

#[test]
fn a_rebalance_source_without_a_limit_is_read_to_the_end_of_the_object() {
    let mut object = source(b"the bytes");
    let mut all = RebalanceSrcReader::new(&mut object, -1);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 8, "the whole buffer is offered to the object");
    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 1, "the last byte of the object is still read");
    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 0, "and then it is over");
}

#[test]
fn a_limit_wider_than_the_object_is_answered_by_the_object() {
    let mut object = source(b"the bytes");
    let mut limited = RebalanceSrcReader::new(&mut object, 100);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 8);
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 1);
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 0, "the object ended before the limit did");
}

#[test]
fn the_versions_of_an_object_are_ordered_from_the_oldest_write_to_the_newest() {
    let at = |seconds: i64| Timestamp::from_secs_nanos(seconds, 0);
    let mut versions = vec![
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_002), ..Default::default() },
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_000), ..Default::default() },
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_001), ..Default::default() },
    ];

    VersionsSorter(&mut versions).reverse();

    assert_eq!(versions.iter().map(|version| version.mod_time).collect::<Vec<_>>(), vec![at(1_700_000_000), at(1_700_000_001), at(1_700_000_002)]);
}

#[test]
fn a_rebalance_that_names_the_same_pool_twice_is_refused() {
    assert_eq!(RebalanceError::SrcDstPoolSame.to_string(), "source and destination pool are the same");
}