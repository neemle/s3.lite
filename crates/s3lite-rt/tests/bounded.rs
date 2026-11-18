//! `read_exact_vec` / `skip_exact`: lengths announced by the data never size an allocation before the bytes arrive.
use s3lite_rt::bounded::{read_exact_vec, skip_exact};
use std::io::{Cursor, ErrorKind, Read};

/// A reader that would hand out zeros forever, to see how much a reader pulls from it.
struct Endless;
impl Read for Endless {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        buffer.fill(0);
        Ok(buffer.len())
    }
}

#[test]
fn an_announced_length_far_beyond_the_data_is_an_eof_not_an_allocation() {
    // usize::MAX / 2 bytes announced, 3 delivered: sizing a Vec from it would abort the test binary.
    for n in [usize::MAX >> 1, 1usize << 40, 5 << 30] {
        let error = read_exact_vec(&mut Cursor::new(b"abc".to_vec()), n).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnexpectedEof, "n={n}");
    }
}

#[test]
fn legitimate_lengths_are_returned_whole() {
    let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
    for n in [0, 1, 4096, 16 * 1024, 16 * 1024 + 1, 200_000] {
        let got = read_exact_vec(&mut Cursor::new(data.clone()), n).unwrap();
        assert_eq!(got, data[..n], "n={n}");
    }
    // the rest of the stream is untouched
    let mut c = Cursor::new(data.clone());
    read_exact_vec(&mut c, 10).unwrap();
    assert_eq!(read_exact_vec(&mut c, 5).unwrap(), data[10..15]);
}

#[test]
fn skip_exact_discards_without_buffering_and_detects_a_short_stream() {
    skip_exact(&mut Endless, 1 << 28).unwrap();
    let mut c = Cursor::new(b"0123456789".to_vec());
    skip_exact(&mut c, 4).unwrap();
    assert_eq!(read_exact_vec(&mut c, 3).unwrap(), b"456");
    let error = skip_exact(&mut Cursor::new(b"ab".to_vec()), 3).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
}
