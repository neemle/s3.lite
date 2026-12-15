//! What the stream reader does with the errors of its source: an interrupted read is retried, an operating system
//! error keeps its code on every later read.
use crate::common::{data, key};
use s3lite_sio::AES_256_GCM;
use std::io::{self, Read};

/// A nonce made at run time; both sides of a comparison in one run get the same one.
fn run_nonce() -> [u8; 8] {
    u64::from(std::process::id()).to_be_bytes()
}

/// A source that is interrupted before every successful read.
struct Interrupted<'a> {
    data: &'a [u8],
    interrupt: bool,
}

impl Read for Interrupted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.interrupt = !self.interrupt;
        if self.interrupt {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.data.read(buffer)
    }
}

/// A source whose device fails.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(5))
    }
}

#[test]
fn an_interrupted_source_is_read_again() {
    let stream = AES_256_GCM.stream(&key()).unwrap();
    let plain = data(3000);
    let nonce = run_nonce();
    let mut expected = Vec::new();
    stream.encrypt_reader(&plain[..], &nonce, None).read_to_end(&mut expected).unwrap();
    let mut sealed = Vec::new();
    let source = Interrupted { data: &plain, interrupt: false };
    stream.encrypt_reader(source, &nonce, None).read_to_end(&mut sealed).unwrap();
    assert_eq!(sealed, expected);
}

#[test]
fn an_operating_system_error_keeps_its_code() {
    let stream = AES_256_GCM.stream(&key()).unwrap();
    let mut reader = stream.encrypt_reader(Broken, &run_nonce(), None);
    for _ in 0..2 {
        let error = reader.read(&mut [0u8; 32]).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(5));
    }
}
