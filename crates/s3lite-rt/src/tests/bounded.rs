//! `read_exact_vec`: lengths announced by the data never size an allocation before the bytes arrive.
use super::support::{Script, Step};
use crate::bounded::read_exact_vec;
use std::io::ErrorKind;

#[test]
fn an_announced_length_far_beyond_the_data_is_an_eof_not_an_allocation() {
    // usize::MAX / 2 bytes announced, 3 delivered: sizing a Vec from it would abort the test binary.
    for announced in [usize::MAX >> 1, 1usize << 40, 5 << 30] {
        let error = read_exact_vec(&mut Script::data(b"abc"), announced).expect_err("short stream");
        assert_eq!(error.kind(), ErrorKind::UnexpectedEof, "announced {announced}");
    }
}

#[test]
fn legitimate_lengths_are_returned_whole_and_the_rest_of_the_stream_is_untouched() {
    let data: Vec<u8> = (0..200_000u32).map(|index| index as u8).collect();
    for length in [0, 1, 4096, 16 * 1024, 16 * 1024 + 1, 200_000] {
        let got = read_exact_vec(&mut Script::owned(data.clone()), length).expect("enough data");
        assert_eq!(got, data[..length], "length {length}");
    }
    let mut script = Script::owned(data.clone());
    read_exact_vec(&mut script, 10).expect("first ten");
    assert_eq!(read_exact_vec(&mut script, 5).expect("next five"), data[10..15]);
}

#[test]
fn a_failing_stream_reports_its_error() {
    let mut script = Script::new(vec![Step::Data(b"ab"), Step::Fail("disk gone")]);
    let error = read_exact_vec(&mut script, 10).expect_err("read error");
    assert_eq!(error.to_string(), "disk gone");
}
