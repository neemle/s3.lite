use super::*;
use anyhow::anyhow;
use std::io::{Cursor, ErrorKind, Read, Write};
use std::time::Duration;

struct FailingRead;
impl std::io::Read for FailingRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("device error"))
    }
}

struct InterruptedOnce<R> {
    source: R,
    interrupted: bool,
}

impl<R: Read> Read for InterruptedOnce<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(ErrorKind::Interrupted.into());
        }
        self.source.read(buffer)
    }
}

#[path = "tests/pipe_open_tests.rs"]
mod pipe_open_tests;
#[path = "tests/writer_deadline_tests.rs"]
mod writer_deadline_tests;
