//! The read-ahead scanner on a source that is interrupted, slow or dropped, and the text of the errors of the decoder.
use super::errors::quote_char;
use super::scanner::{new_scanner, MAX_INT};
use super::ERR_SYNTAX;
use std::io::Read;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Serves `chunks` one per read; a chunk can be preceded by an interruption and by a pause.
struct Script {
    chunks: Vec<(bool, Duration, Vec<u8>)>,
    next: usize,
    interrupted: bool,
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let Some((interrupt, pause, bytes)) = self.chunks.get(self.next) else { return Ok(0) };
        if *interrupt && !std::mem::replace(&mut self.interrupted, true) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        self.interrupted = false;
        std::thread::sleep(*pause);
        buffer[..bytes.len()].copy_from_slice(bytes);
        self.next += 1;
        Ok(bytes.len())
    }
}

fn script(chunks: Vec<(bool, u64, Vec<u8>)>) -> Box<Script> {
    Box::new(Script { chunks: chunks.into_iter().map(|(interrupt, millis, bytes)| (interrupt, Duration::from_millis(millis), bytes)).collect(), next: 0, interrupted: false })
}

#[test]
fn an_interrupted_read_is_tried_again() {
    let mut scanner = new_scanner(script(vec![(true, 0, b"ab".to_vec()), (true, 0, b"cd".to_vec())]));
    let bytes: Vec<u8> = (0..4).map(|_| scanner.next()).collect();
    assert_eq!(bytes, b"abcd");
}

#[test]
fn a_scanner_that_settles_does_not_wait_for_a_slow_source_longer_than_a_moment() {
    let first = vec![b'x'; 4095];
    let mut scanner = new_scanner(script(vec![(false, 0, first), (false, 400, b"y".to_vec())]));
    scanner.settle = true;
    let started = Instant::now();
    // the first byte of the second chunk: the fill that follows the first chunk is waited for, up to a bound
    for _ in 0..4096 {
        scanner.next();
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(scanner.cur(), b'y');
}

#[test]
fn a_scanner_that_is_dropped_tells_where_the_input_ends() {
    let scanner = new_scanner(script(vec![(false, 0, vec![b'x'; 4095]), (false, 0, vec![b'y'; 4095]), (false, 0, vec![b'z'; 4095])]));
    let end = scanner.end.clone();
    drop(scanner);
    let started = Instant::now();
    while end.load(Ordering::SeqCst) == MAX_INT && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(end.load(Ordering::SeqCst), MAX_INT);
}

#[test]
fn the_characters_of_an_error_are_quoted_the_way_reference_does() {
    for (byte, quoted) in [
        (b'\'', "'\\''"),
        (b'"', "'\"'"),
        (b'a', "'a'"),
        (0x07, "'\\a'"),
        (0x08, "'\\b'"),
        (0x0c, "'\\f'"),
        (b'\n', "'\\n'"),
        (b'\r', "'\\r'"),
        (b'\t', "'\\t'"),
        (0x0b, "'\\v'"),
        (b'\\', "'\\\\'"),
        (0x00, "'\\x00'"),
        (0x1f, "'\\x1f'"),
        (0x7f, "'\\x7f'"),
        (0x85, "'\\u0085'"),
        (0xa0, "'\\u00a0'"),
        (0xad, "'\\u00ad'"),
        (0xe9, "'é'"),
    ] {
        assert_eq!(quote_char(byte), quoted, "{byte:#x}");
    }
}

#[test]
fn an_error_of_the_decoder_names_the_character_the_position_and_the_error_of_the_source() {
    let mut error = ERR_SYNTAX;
    error.context = "after object key".to_string();
    error.at_char = b'\'';
    error.pos = [3, 14];
    assert_eq!(error.to_string(), "invalid character after object key: '\\'' [3,14]");
    error.reader_err = Some(std::sync::Arc::new(anyhow::anyhow!("the source failed")));
    assert_eq!(error.to_string(), "invalid character after object key: '\\'' [3,14]\nreader error: the source failed");
}

/// A source that fails.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the source broke"))
    }
}

#[test]
fn a_source_that_fails_ends_the_input_and_the_error_is_kept() {
    let mut scanner = new_scanner(Box::new(Broken));
    assert_eq!(scanner.next(), 0);
    assert_eq!(scanner.reader_err.lock().as_ref().map(ToString::to_string).as_deref(), Some("the source broke"));
}
