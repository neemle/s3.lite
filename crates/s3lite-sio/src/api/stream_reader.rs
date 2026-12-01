use std::sync::Arc;
use std::collections::VecDeque;
use std::io::{self, Read};
use crate::format::{
    AEAD, NOT_AUTHENTIC, SioError,
    TAG_SIZE, io_err,
};
use crate::api::encrypt_decrypt::stream_header;
use crate::api::DEFAULT_BUF_SIZE;
use crate::api::Stream;

/// StreamReader is the reader returned by Stream::{Encrypt,Decrypt}Reader.
pub struct StreamReader<R> {
    pub(super) src: R,
    pub(super) aead: Arc<AEAD>,
    pub(super) nonce: [u8; 8],
    pub(super) ad: Vec<u8>,
    pub(super) encrypt: bool,
    pub(super) counter: u32,
    pub(super) pending: Vec<u8>,
    pub(super) out: VecDeque<u8>,
    pub(super) src_done: bool,
    pub(super) finished: bool,
    err: Option<StreamError>,
}

enum StreamError {
    Source(Arc<io::Error>),
    Authentication(SioError),
}

impl StreamError {
    fn to_io_error(&self) -> io::Error {
        match self {
            Self::Authentication(error) => io_err(*error),
            Self::Source(error) => match error.raw_os_error() {
                Some(code) => io::Error::from_raw_os_error(code),
                None => io::Error::new(error.kind(), Arc::clone(error)),
            },
        }
    }
}

impl<R: Read> StreamReader<R> {
pub(super) fn new(source: R, stream: &Stream, nonce: &[u8], ad: Option<&[u8]>, encrypt: bool) -> StreamReader<R> {
        let (n, ad_base) = stream_header(&stream.aead, nonce, ad);
        StreamReader { src: source, aead: stream.aead.clone(), nonce: n, ad: ad_base, encrypt, counter: 1, pending: Vec::new(), out: VecDeque::new(), src_done: false, finished: false, err: None }
    }

pub(super) fn chunk_nonce(&self) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[..8].copy_from_slice(&self.nonce);
        n[8..].copy_from_slice(&self.counter.to_le_bytes());
        n
    }

    pub(super) fn step(&mut self) {
        let in_chunk = if self.encrypt { DEFAULT_BUF_SIZE } else { DEFAULT_BUF_SIZE + TAG_SIZE };
        if let Err(error) = self.fill(in_chunk) {
            self.err = Some(StreamError::Source(Arc::new(error)));
            return;
        }
        let (chunk, last): (Vec<u8>, bool) = if self.pending.len() > in_chunk {
            (self.pending.drain(..in_chunk).collect(), false)
        } else {
            (std::mem::take(&mut self.pending), true)
        };
        let nonce = self.chunk_nonce();
        let mut ad_frag = self.ad.clone();
        ad_frag[0] = if last { 0x80 } else { 0x00 };
        if let Err(error) = self.transform(&nonce, &ad_frag, &chunk) {
            self.err = Some(StreamError::Authentication(error));
            return;
        }
        self.counter = self.counter.wrapping_add(1);
        if last {
            self.finished = true;
        }
    }

/// Reads from the source until `pending` holds inChunk+1 bytes (to know the chunk is not the last one) or it ended.
    fn fill(&mut self, in_chunk: usize) -> io::Result<()> {
        while self.pending.len() <= in_chunk && !self.src_done {
            let mut temporary = vec![0u8; in_chunk + 1 - self.pending.len()];
            match self.src.read(&mut temporary) {
                Ok(0) => self.src_done = true,
                Ok(n) => self.pending.extend_from_slice(&temporary[..n]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

/// Seals (encrypt) or opens (decrypt) one chunk into the output.
    fn transform(&mut self, nonce: &[u8; 12], ad_frag: &[u8], chunk: &[u8]) -> std::result::Result<(), SioError> {
        if self.encrypt {
            let ct = self.aead.seal(nonce, ad_frag, chunk);
            self.out.extend(ct);
            return Ok(());
        }
        if chunk.len() < TAG_SIZE {
            return Err(NOT_AUTHENTIC);
        }
        let plain = self.aead.open(nonce, ad_frag, chunk)?;
        self.out.extend(plain);
        Ok(())
    }

/// Moves what has been produced into `dst`.
    fn copy_out(&mut self, destination: &mut [u8]) -> usize {
        let n = std::cmp::min(destination.len(), self.out.len());
        for (i, byte) in self.out.drain(..n).enumerate() {
            destination[i] = byte;
        }
        n
    }
}

impl<R: Read> Read for StreamReader<R> {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if !self.out.is_empty() {
                return Ok(self.copy_out(destination));
            }
            if let Some(error) = &self.err {
                return Err(error.to_io_error());
            }
            if self.finished {
                return Ok(0);
            }
            self.step();
        }
    }
}

#[cfg(test)]
#[path = "stream_reader_io_tests.rs"]
mod io_tests;
