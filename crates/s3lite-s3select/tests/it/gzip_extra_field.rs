//! The gzip FEXTRA field announces its own length (16 bit): the header reader skips it through a fixed buffer, keeps
//! the io.ReadFull error identities of Go (nothing read = EOF, cut inside = ErrUnexpectedEOF) and still decodes a
//! stream whose header carries a large extra field.
use flate2::{Compression, GzBuilder};
use s3lite_s3select::internal::s3select::{gzip_new_reader, CompErr};
use std::io::{Cursor, Read, Write};

fn gz_with_extra(extra: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut w = GzBuilder::new().extra(extra.to_vec()).write(Vec::new(), Compression::default());
    w.write_all(payload).unwrap();
    w.finish().unwrap()
}

fn open(bytes: Vec<u8>) -> Result<Vec<u8>, CompErr> {
    let mut r = gzip_new_reader(Box::new(Cursor::new(bytes)))?;
    let mut out = Vec::new();
    r.read_to_end(&mut out).map_err(|e| CompErr::from_io(&e).cloned().unwrap_or(CompErr::Flate(e.to_string())))?;
    Ok(out)
}

/// The 10 byte gzip header with FEXTRA set and an extra length of `xlen`, followed by `body`.
fn header_with_xlen(xlen: u16, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 0xff];
    b.extend_from_slice(&xlen.to_le_bytes());
    b.extend_from_slice(body);
    b
}

#[test]
fn a_maximal_extra_field_is_skipped_and_the_payload_decodes() {
    let payload = b"payload after a 65535 byte extra field".repeat(50);
    for xlen in [0usize, 1, 4095, 4096, 4097, 65535] {
        let got = open(gz_with_extra(&vec![7u8; xlen], &payload)).unwrap_or_else(|e| panic!("xlen {xlen}: {e:?}"));
        assert_eq!(got, payload, "xlen {xlen}");
    }
}

#[test]
fn an_extra_field_longer_than_the_stream_is_an_unexpected_eof() {
    for xlen in [4u16, 4096, 5000, 65535] {
        let error = open(header_with_xlen(xlen, &[1, 2, 3])).unwrap_err();
        assert_eq!(error, CompErr::UnexpectedEof, "xlen {xlen}");
    }
}

#[test]
fn a_stream_that_ends_right_after_the_extra_length_is_an_eof() {
    assert_eq!(open(header_with_xlen(10, &[])).unwrap_err(), CompErr::Eof);
}
