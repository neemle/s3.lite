//! The msgp record of the space a decommissioning pool reports: the record a node writes for its admin, and the
//! partial record it must refuse instead of reading it as zeroes.
use super::*;

#[test]
fn the_space_a_pool_reports_for_its_decommission_is_written_and_read_back() {
    let space = PoolSpaceInfo { free: 40, total: 100, used: 60 };
    let written = space.marshal_msg(Vec::new()).expect("a record of three integers is always writable");

    let mut read = PoolSpaceInfo::default();
    let rest = read.unmarshal_msg(&written).expect("the record the node wrote is readable");

    assert!(rest.is_empty(), "the record holds one value and nothing after it: {rest:?}");
    assert_eq!((read.free, read.total, read.used), (40, 100, 60), "every number of the space comes back as it was written");
}

#[test]
fn a_space_record_that_ends_before_its_last_number_is_refused() {
    let written = PoolSpaceInfo { free: 40, total: 100, used: 60 }.marshal_msg(Vec::new()).expect("a record of three integers is always writable");

    for length in 0..written.len() {
        assert!(PoolSpaceInfo::default().unmarshal_msg(&written[..length]).is_err(), "a record cut at {length} of {} bytes is a partial write, not a space of zeroes", written.len());
    }
}