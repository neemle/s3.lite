//! The gzip FEXTRA field announces its own length (16 bit): the header reader skips it through a fixed buffer, keeps
//! the io.ReadFull error identities of the reference (nothing read = EOF, cut inside = ErrUnexpectedEOF) and still
//! decodes a stream whose header carries a large extra field.
use flate2::{Compression, GzBuilder};
use super::{gzip_new_reader, CompErr};
use std::io::{Cursor, Read, Write};

fn gz_with_extra(extra: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut w = GzBuilder::new().extra(extra.to_vec()).write(Vec::new(), Compression::default());
    w.write_all(payload).unwrap();
    w.finish().unwrap()
}

fn open(bytes: Vec<u8>) -> Result<Vec<u8>, CompErr> {
    let mut test_gzip_new_reader = gzip_new_reader(Box::new(Cursor::new(bytes)))?;
    let mut out = Vec::new();
    test_gzip_new_reader.read_to_end(&mut out).map_err(|error| CompErr::from_io(&error).cloned().unwrap_or(CompErr::Flate(error.to_string())))?;
    Ok(out)
}

/// The 10 byte gzip header with FEXTRA set and an extra length of `xlen`, followed by `body`.
fn header_with_xlen(xlen: u16, body: &[u8]) -> Vec<u8> {
    let mut gzip_bytes = vec![0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 0xff];
    gzip_bytes.extend_from_slice(&xlen.to_le_bytes());
    gzip_bytes.extend_from_slice(body);
    gzip_bytes
}

#[test]
fn a_maximal_extra_field_is_skipped_and_the_payload_decodes() {
    let payload = b"payload after a 65535 byte extra field".repeat(50);
    for xlen in [0usize, 1, 4095, 4096, 4097, 65535] {
        let got = open(gz_with_extra(&vec![7u8; xlen], &payload)).unwrap_or_else(|error| panic!("xlen {xlen}: {error:?}"));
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

#[test]
fn a_header_that_ends_before_its_own_checksum_is_cut() {
    // FHCRC is set: two bytes of checksum follow the fixed header
    let fixed = vec![0x1f, 0x8b, 8, 2, 0, 0, 0, 0, 0, 0xff];
    assert_eq!(open(fixed.clone()).unwrap_err(), CompErr::Eof);
    assert_eq!(open([fixed, vec![0x12]].concat()).unwrap_err(), CompErr::UnexpectedEof);
}
