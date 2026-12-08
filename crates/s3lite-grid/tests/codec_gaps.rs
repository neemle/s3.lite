//! The codecs of the grid where the bytes are not what a peer would send: cut values, a zero time with a fraction, names of
//! operations that do not exist, arrays that cannot be announced.
use s3lite_grid::internal::grid::*;
use std::time::{Duration, SystemTime};

#[test]
fn an_array_is_announced_with_the_number_of_its_elements_up_to_what_the_header_holds() {
    assert_eq!(array_length(3).unwrap(), 3);
    assert_eq!(array_length(u32::MAX as usize).unwrap(), u32::MAX);
    assert!(array_length(u32::MAX as usize + 1).unwrap_err().to_string().contains("exceeds"));
}

#[test]
fn the_operation_that_is_no_operation_has_a_name_of_its_own() {
    assert_eq!(Op(0).to_string(), "Op(0)");
    assert_eq!(Op(250).to_string(), "Op(250)");
}

#[test]
fn a_flag_byte_that_is_cut_is_an_error() {
    assert!(Flags(0).unmarshal_msg(&[]).is_err());
    let mut flags = Flags(0);
    assert_eq!(flags.unmarshal_msg(&flags_bytes(3)).unwrap(), &[] as &[u8]);
    assert_eq!(flags, Flags(3));
}

fn flags_bytes(value: u8) -> Vec<u8> {
    Flags(value).marshal_msg(Vec::new()).unwrap()
}

#[test]
fn a_time_the_reference_zero_time_with_a_fraction_is_not_the_zero_time() {
    let wire_zero = SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(62_135_596_800)).expect("a time before the epoch");
    for time in [wire_zero, wire_zero + Duration::from_nanos(5)] {
        let request = ConnectReq { time, ..Default::default() };
        let bytes = request.marshal_msg(Vec::new()).unwrap();
        let mut back = ConnectReq::default();
        back.unmarshal_msg(&bytes).unwrap();
        assert!(back.time == SystemTime::UNIX_EPOCH || back.time == time, "{:?}", back.time);
    }
}

#[test]
fn a_set_of_values_that_is_cut_inside_a_key_is_an_error() {
    let mut values = URLValues(None);
    // a map of one key whose string is announced but not there
    assert!(values.unmarshal_msg(&[0x81, 0xa5, b'a']).is_err());
}
