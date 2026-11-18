//! Sync `Read` / `Write` adapters: output-type polymorphism, partial IO, IO failures, close semantics.
use crate::common::*;
use s3lite_sio::*;
use std::io::{Read, Write};

fn read_in_pieces(mut r: impl Read, piece: usize) -> std::io::Result<Vec<u8>> {
    let (mut out, mut buffer) = (Vec::new(), vec![0u8; piece]);
    loop {
        match r.read(&mut buffer)? {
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
    let mut r: DareReader<Src> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
    assert_eq!(r.read(&mut []).unwrap(), 0);
    assert_eq!(read_in_pieces(r, 8).unwrap(), b"abc");
}

#[test]
fn reader_end_of_stream_is_repeatable() {
    let mut r: DareReader<Src> = encrypt_reader(Src::new(b""), open_cfg()).unwrap();
    let mut buffer = [0u8; 8];
    assert_eq!((r.read(&mut buffer).unwrap(), r.read(&mut buffer).unwrap()), (0, 0));
}

#[test]
fn a_failing_source_surfaces_its_error() {
    let mut r: DareReader<Src> = encrypt_reader(Src::failing(&data(100)), cfg(V20, AES_GCM)).unwrap();
    let e = read_in_pieces(&mut r, 64).unwrap_err();
    assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::Other, "boom"));
    let mut r: DareReader<Src> = decrypt_reader(Src::failing(b""), open_cfg()).unwrap();
    assert_eq!(r.read(&mut [0u8; 4]).unwrap_err().to_string(), "boom");
}

#[test]
fn writers_match_the_one_shot_output_for_any_write_pattern() {
    let plain = data(150000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    for piece in [1usize, 1000, 65536, 150000] {
        let mut w: DareWriter<TestWriter> = encrypt_writer(TestWriter::default(), cfg(V20, AES_GCM)).unwrap();
        for chunk in plain.chunks(piece.min(20000)) {
            w.write_all(chunk).unwrap();
        }
        w.close().unwrap();
        assert_eq!(w.into_inner().out, ct, "piece {piece}");
        let mut d: DareWriter<TestWriter> = decrypt_writer(TestWriter::default(), open_cfg()).unwrap();
        for chunk in ct.chunks(piece.min(20000)) {
            d.write_all(chunk).unwrap();
        }
        d.close().unwrap();
        assert_eq!(d.into_inner().out, plain, "piece {piece}");
    }
}

#[test]
fn boxed_writers_deliver_complete_packages_without_close() {
    let ct = seal(cfg(V20, AES_GCM), b"boxed");
    let mut d: Box<dyn Write + Send> = decrypt_writer(Vec::new(), open_cfg()).unwrap();
    d.write_all(&ct).unwrap();
    d.flush().unwrap();
    let mut e: Box<dyn Write + Send> = encrypt_writer(Vec::new(), cfg(V20, AES_GCM)).unwrap();
    e.write_all(b"boxed").unwrap();
    e.flush().unwrap();
}

#[test]
fn writers_cope_with_a_destination_that_accepts_few_bytes_per_call() {
    let plain = data(70000);
    let destination = TestWriter { max: 3, ..Default::default() };
    let mut w: DareWriter<TestWriter> = encrypt_writer(destination, cfg(V20, AES_GCM)).unwrap();
    w.write_all(&plain).unwrap();
    w.flush().unwrap();
    w.close().unwrap();
    assert_eq!(w.into_inner().out, seal(cfg(V20, AES_GCM), &plain));
}

#[test]
fn flush_and_close_reach_the_destination() {
    let mut w: DareWriter<TestWriter> = encrypt_writer(TestWriter::default(), cfg(V20, AES_GCM)).unwrap();
    w.write_all(b"x").unwrap();
    w.flush().unwrap();
    w.close().unwrap();
    w.close().unwrap(); // closing twice is a no-op
    let destination = w.into_inner();
    assert_eq!(destination.flushes, 2, "one flush() and one from the first Close()");
    assert_eq!(destination.out.len(), 33);
}

#[test]
fn writing_after_close_fails() {
    let mut w: DareWriter<TestWriter> = encrypt_writer(TestWriter::default(), cfg(V20, AES_GCM)).unwrap();
    w.close().unwrap();
    let e = w.write(b"late").unwrap_err();
    assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::Other, "sio: write on closed writer"));
}

#[test]
fn destination_failures_are_reported_by_write_flush_and_close() {
    let fail = |f: fn(&mut TestWriter)| {
        let mut destination = TestWriter::default();
        f(&mut destination);
        encrypt_writer::<_, DareWriter<TestWriter>>(destination, cfg(V20, AES_GCM)).unwrap()
    };
    let mut w = fail(|d| d.fail_write = true);
    w.write_all(b"data").unwrap(); // buffered: the package is only complete at Close
    assert_eq!(w.close().unwrap_err().to_string(), "disk full");
    let mut w = fail(|d| d.fail_write = true);
    assert_eq!(w.write_all(&data(70000)).unwrap_err().to_string(), "disk full");
    let mut w = fail(|d| d.zero_write = true);
    w.write_all(b"data").unwrap();
    let e = w.close().unwrap_err();
    assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::WriteZero, "failed to write"));
    let mut w = fail(|d| d.fail_flush = true);
    assert_eq!(w.flush().unwrap_err().to_string(), "flush failed");
    let mut w = fail(|d| d.fail_flush = true);
    w.write_all(b"d").unwrap();
    assert_eq!(w.close().unwrap_err().to_string(), "flush failed");
}

#[test]
fn decrypt_writer_rejects_tampered_and_truncated_streams() {
    let ct = seal(cfg(V20, AES_GCM), &data(1000));
    let mut bad = ct.clone();
    bad[20] ^= 1;
    let mut d: DareWriter<TestWriter> = decrypt_writer(TestWriter::default(), open_cfg()).unwrap();
    let e = d.write(&bad).unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::InvalidData, NOT_AUTHENTIC));
    let mut d: DareWriter<TestWriter> = decrypt_writer(TestWriter::default(), open_cfg()).unwrap();
    d.write_all(&ct[..ct.len() - 1]).unwrap();
    let e = d.close().unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
}

#[test]
fn a_decrypt_writer_without_close_does_not_vouch_for_completeness() {
    let ct = seal(cfg(V20, AES_GCM), &data(150000));
    let mut d: DareWriter<TestWriter> = decrypt_writer(TestWriter::default(), open_cfg()).unwrap();
    d.write_all(&ct[..PKG]).unwrap(); // only the first, non-final package
    assert_eq!(d.close().unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(d.into_inner().out, data(150000)[..65536], "the verified package was released, the truncation reported");
}

#[test]
fn close_after_a_rejected_write_reports_the_same_error() {
    let mut bad = seal(cfg(V20, AES_GCM), &data(1000));
    bad[20] ^= 1;
    let mut d: DareWriter<TestWriter> = decrypt_writer(TestWriter::default(), open_cfg()).unwrap();
    assert!(d.write(&bad).is_err());
    assert_eq!(io_root(&d.close().unwrap_err()), NOT_AUTHENTIC);
    assert!(d.into_inner().out.is_empty(), "nothing of the rejected package was released");
}

#[test]
fn flush_drains_what_a_failed_write_left_behind() {
    let destination = TestWriter { fail_write: true, ..Default::default() };
    let mut w: DareWriter<TestWriter> = encrypt_writer(destination, cfg(V20, AES_GCM)).unwrap();
    assert_eq!(w.write(&data(70000)).unwrap_err().to_string(), "disk full");
    assert_eq!(w.flush().unwrap_err().to_string(), "disk full");
}

#[test]
fn a_truncated_source_is_reported_when_the_source_ends() {
    let ct = seal(cfg(V20, AES_GCM), &data(1000));
    let mut r: DareReader<Src> = decrypt_reader(Src::new(&ct[..ct.len() - 1]), open_cfg()).unwrap();
    let e = read_in_pieces(&mut r, 100).unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
    assert_eq!(r.read(&mut [0u8; 4]).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}
