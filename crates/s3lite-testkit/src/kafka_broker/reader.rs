use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Big-endian reads from a request; a request too short for what it announces is a bug of the test, so it panics.
pub(super) struct Reader<'bytes> {
    pub(super) bytes: &'bytes [u8],
}

impl<'bytes> Reader<'bytes> {
fn take(&mut self, count: usize) -> &'bytes [u8] {
        let (head, tail) = self.bytes.split_at(count);
        self.bytes = tail;
        head
    }

pub(super) fn int8(&mut self) -> i8 {
        i8::from_be_bytes([self.take(1)[0]])
    }

pub(super) fn int16(&mut self) -> i16 {
        i16::from_be_bytes(self.take(2).try_into().expect("two bytes"))
    }

pub(super) fn int32(&mut self) -> i32 {
        i32::from_be_bytes(self.take(4).try_into().expect("four bytes"))
    }

pub(super) fn int64(&mut self) -> i64 {
        i64::from_be_bytes(self.take(8).try_into().expect("eight bytes"))
    }

pub(super) fn string(&mut self) -> String {
        self.nullable_string().unwrap_or_default()
    }

pub(super) fn nullable_string(&mut self) -> Option<String> {
        let length = self.int16();
        usize::try_from(length).ok().map(|length| String::from_utf8_lossy(self.take(length)).into_owned())
    }

pub(super) fn bytes(&mut self) -> &'bytes [u8] {
        let length = self.int32();
        self.take(usize::try_from(length).unwrap_or_default())
    }

/// A zig-zag variable-length integer.
    pub(super) fn varint(&mut self) -> i64 {
        let mut value: u64 = 0;
        let mut shift = 0;
        loop {
            let byte = self.take(1)[0];
            value |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                return ((value >> 1) as i64) ^ -((value & 1) as i64);
            }
        }
    }

/// Bytes behind a varint length; a negative length is null.
    pub(super) fn varint_bytes(&mut self) -> Option<Vec<u8>> {
        let length = self.varint();
        usize::try_from(length).ok().map(|length| self.take(length).to_vec())
    }
}
