//! Sync `Read` adapters: output-type polymorphism, partial IO, IO failures.
use crate::common::{Src, V20, cfg, data, io_root, open_cfg, seal};
use s3lite_sio::{AES_GCM, DareReader, ERR_UNEXPECTED_EOF, decrypt_reader, encrypt_reader};
use std::io::Read;

fn read_in_pieces(mut read: impl Read, piece: usize) -> std::io::Result<Vec<u8>> {
    let (mut out, mut buffer) = (Vec::new(), vec![0u8; piece]);
    loop {
        match read.read(&mut buffer)? {
            0 => return Ok(out),
            n => out.extend_from_slice(&buffer[..n]),
        }
    }
}

#[test]
fn readers_work_with_every_output_type_and_buffer_size() {
    let plain = data(150000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    for piece in [1usize, 7, 4096, 100_000] {
        let enc: Box<dyn Read + Send> = encrypt_reader(Src::new(&plain), cfg(V20, AES_GCM)).unwrap();
        assert_eq!(read_in_pieces(enc, piece).unwrap(), ct, "encrypt, piece {piece}");
        let dec: Box<dyn Read + Send> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
        assert_eq!(read_in_pieces(dec, piece).unwrap(), plain, "decrypt, piece {piece}");
    }
    let concrete: DareReader<Src> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
    assert_eq!(read_in_pieces(concrete, 999).unwrap(), plain);
}

#[test]
fn an_empty_destination_buffer_reads_zero_bytes() {
    let ct = seal(cfg(V20, AES_GCM), b"abc");
    let mut test_decrypt_reader: DareReader<Src> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
    assert_eq!(test_decrypt_reader.read(&mut []).unwrap(), 0);
    assert_eq!(read_in_pieces(test_decrypt_reader, 8).unwrap(), b"abc");
}

#[test]
fn reader_end_of_stream_is_repeatable() {
    let mut test_encrypt_reader: DareReader<Src> = encrypt_reader(Src::new(b""), open_cfg()).unwrap();
    let mut buffer = [0u8; 8];
    assert_eq!((test_encrypt_reader.read(&mut buffer).unwrap(), test_encrypt_reader.read(&mut buffer).unwrap()), (0, 0));
}

#[test]
fn a_failing_source_surfaces_its_error() {
    let mut value: DareReader<Src> = encrypt_reader(Src::failing(&data(100)), cfg(V20, AES_GCM)).unwrap();
    let error = read_in_pieces(&mut value, 64).unwrap_err();
    assert_eq!((error.kind(), error.to_string().as_str()), (std::io::ErrorKind::Other, "boom"));
    let mut value: DareReader<Src> = decrypt_reader(Src::failing(b""), open_cfg()).unwrap();
    assert_eq!(value.read(&mut [0u8; 4]).unwrap_err().to_string(), "boom");
}

#[test]
fn a_truncated_source_is_reported_when_the_source_ends() {
    let ct = seal(cfg(V20, AES_GCM), &data(1000));
    let mut test_decrypt_reader: DareReader<Src> = decrypt_reader(Src::new(&ct[..ct.len() - 1]), open_cfg()).unwrap();
    let error = read_in_pieces(&mut test_decrypt_reader, 100).unwrap_err();
    assert_eq!((error.kind(), io_root(&error)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
    assert_eq!(test_decrypt_reader.read(&mut [0u8; 4]).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}
