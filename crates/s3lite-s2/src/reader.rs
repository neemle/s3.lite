//! The stream readers: the async `Reader` and the `std::io::Read` form `ReaderSync`, both over the push decoder.
use crate::decoder::{Decoder, ReaderOption, Step};
use crate::format::err_unexpected_eof;
use anyhow::{anyhow, Result};
use std::io::Read;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

/// The decoder and the decoded chunk that is being handed out.
struct Output {
    decoder: Decoder,
    chunk: Vec<u8>,
    taken: usize,
    /// The source has no more input.
    ended: bool,
}

impl Output {
    fn new(options: &[ReaderOption]) -> Output {
        Output { decoder: Decoder::new(options), chunk: Vec::new(), taken: 0, ended: false }
    }

    /// Asks to skip `count` more decoded bytes (applied lazily on the next reads).
    fn skip(&mut self, count: i64) -> Result<()> {
        if count < 0 {
            return Err(anyhow!("attempted negative skip"));
        }
        self.decoder.skip += count;
        Ok(())
    }

    /// The next up to `limit` decoded bytes after a pending skip is applied to them; empty when the current chunk is used up.
    fn take(&mut self, limit: usize) -> &[u8] {
        let skipped = std::cmp::min(self.decoder.skip as usize, self.chunk.len() - self.taken);
        self.taken += skipped;
        self.decoder.skip -= skipped as i64;
        let end = self.taken + std::cmp::min(limit, self.chunk.len() - self.taken);
        let bytes = &self.chunk[self.taken..end];
        self.taken = end;
        bytes
    }

    fn next_step(&mut self) -> Result<Step> {
        self.decoder.next(self.ended)
    }

    fn store(&mut self, data: Vec<u8>) {
        self.chunk = data;
        self.taken = 0;
    }

    /// The end of the stream: a skip past the end is an error.
    fn finish(&self) -> Result<()> {
        if self.decoder.skip > 0 {
            return Err(err_unexpected_eof());
        }
        Ok(())
    }
}

/// An async reader that decompresses an S2 or Snappy framed stream.
pub struct Reader {
    source: Box<dyn AsyncRead + Send + Unpin>,
    output: Output,
    scratch: Vec<u8>,
}

/// Returns a reader that decompresses from `reader` using the framing format.
pub fn new_reader<R: AsyncRead + Send + Unpin + 'static>(reader: R, options: Vec<ReaderOption>) -> Reader {
    Reader { source: Box::new(reader), output: Output::new(&options), scratch: vec![0u8; 64 << 10] }
}

impl Reader {
    /// Skips `count` bytes forward in the decompressed output (applied lazily on the next read).
    pub fn skip(&mut self, count: i64) -> Result<()> {
        self.output.skip(count)
    }

    /// Reads the next piece of compressed input into the decoder (an empty read is the end of the source).
    fn poll_more(&mut self, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let mut read_buf = ReadBuf::new(&mut self.scratch);
        ready!(Pin::new(&mut self.source).poll_read(cx, &mut read_buf))?;
        match read_buf.filled().len() {
            0 => self.output.ended = true,
            length => self.output.decoder.push(&self.scratch[..length]),
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncRead for Reader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            let bytes = this.output.take(buffer.remaining());
            if !bytes.is_empty() {
                buffer.put_slice(bytes);
                return Poll::Ready(Ok(()));
            }
            match this.output.next_step().map_err(std::io::Error::other)? {
                Step::Data(data) => this.output.store(data),
                Step::Done => return Poll::Ready(this.output.finish().map_err(std::io::Error::other)),
                Step::NeedMore => ready!(this.poll_more(cx))?,
            }
        }
    }
}

/// The `std::io::Read` form of [`Reader`].
pub struct ReaderSync<R: Read> {
    source: R,
    output: Output,
}

/// Returns a `std::io::Read` that decompresses from `reader` using the framing format.
pub fn new_reader_sync<R: Read>(reader: R) -> ReaderSync<R> {
    new_reader_sync_opts(reader, Vec::new())
}

/// [`new_reader_sync`] with reader options.
pub fn new_reader_sync_opts<R: Read>(reader: R, options: Vec<ReaderOption>) -> ReaderSync<R> {
    ReaderSync { source: reader, output: Output::new(&options) }
}

impl<R: Read> ReaderSync<R> {
    /// Takes exactly what the next chunk header or body is missing from the source (the bytes scanned are what the
    /// reader asked for, like Reader.readFull); the end of the input is noted.
    fn fill_next(&mut self) -> std::io::Result<()> {
        let wanted = self.output.decoder.need();
        let mut buffer = vec![0u8; wanted];
        let mut got = 0;
        while got < wanted {
            match self.source.read(&mut buffer[got..]) {
                Ok(0) => {
                    self.output.ended = true;
                    break;
                }
                Ok(length) => got += length,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.output.decoder.push(&buffer[..got]);
        Ok(())
    }
}

impl<R: Read> Read for ReaderSync<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            let bytes = self.output.take(buffer.len());
            if !bytes.is_empty() {
                buffer[..bytes.len()].copy_from_slice(bytes);
                return Ok(bytes.len());
            }
            match self.output.next_step().map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))? {
                Step::Data(data) => self.output.store(data),
                Step::Done => return Ok(0),
                Step::NeedMore => self.fill_next()?,
            }
        }
    }
}
