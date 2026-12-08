//! The S2 stream writer: blocks of at most `block_size` bytes become compressed or stored chunks, optionally padded to a
//! multiple of a size; closing it can hand out the stream index.
use crate::encoder::encode_block;
use crate::format::{
    append_uvarint, crc, set_chunk_length, CHUNK_TYPE_COMPRESSED_DATA, CHUNK_TYPE_PADDING, CHUNK_TYPE_UNCOMPRESSED_DATA, DEFAULT_BLOCK_SIZE, MAGIC_CHUNK,
    MAX_BLOCK_SIZE, MIN_BLOCK_SIZE, SKIPPABLE_FRAME_HEADER,
};
use crate::index::Index;
use anyhow::{anyhow, Result};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// An option of [`new_writer`].
#[derive(Debug, Clone)]
pub enum WriterOption {
    BlockSize(usize),
    Concurrency(usize),
    Padding(usize),
    PaddingSeed(u64),
    BetterCompression,
}

pub fn writer_block_size(size: usize) -> WriterOption {
    WriterOption::BlockSize(size)
}
/// The encoder is sequential: the count is only validated.
pub fn writer_concurrency(count: usize) -> WriterOption {
    WriterOption::Concurrency(count)
}
pub fn writer_padding(multiple: usize) -> WriterOption {
    WriterOption::Padding(multiple)
}
/// Seeds the generator of the padding bytes (the reference option takes a `*rand.Rand`).
pub fn writer_padding_seed(seed: u64) -> WriterOption {
    WriterOption::PaddingSeed(seed)
}
/// Accepted for the callers of the reference API: the native encoder has the one level.
pub fn writer_better_compression() -> WriterOption {
    WriterOption::BetterCompression
}

/// An async writer that compresses what it is given into the S2 stream format.
pub struct Writer {
    sink: Box<dyn AsyncWrite + Send + Unpin>,
    block_size: usize,
    padding: usize,
    padding_source: StdRng,
    buffer: Vec<u8>,
    wrote_header: bool,
    written: i64,
    uncompressed_written: i64,
    index: Index,
    closed: bool,
    option_error: Option<&'static str>,
}

/// Returns a writer that compresses data to `sink` using the S2 framing format. Options are applied in order; an
/// invalid option puts the writer in an error state that the first write or close reports.
pub fn new_writer<W: AsyncWrite + Send + Unpin + 'static>(sink: W, options: Vec<WriterOption>) -> Writer {
    let mut writer = Writer {
        sink: Box::new(sink),
        block_size: DEFAULT_BLOCK_SIZE,
        padding: 0,
        padding_source: StdRng::from_rng(&mut rand::rng()),
        buffer: Vec::new(),
        wrote_header: false,
        written: 0,
        uncompressed_written: 0,
        index: Index::default(),
        closed: false,
        option_error: None,
    };
    for option in options {
        if let Err(message) = writer.apply_option(option) {
            writer.option_error = Some(message);
            return writer;
        }
    }
    writer.index.reset(writer.block_size);
    writer
}

impl Writer {
    /// Applies one option; an invalid one is reported by its message.
    fn apply_option(&mut self, option: WriterOption) -> std::result::Result<(), &'static str> {
        match option {
            WriterOption::BlockSize(size) if !(MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&size) => return Err("s2: block size too large. Must be <= 4MB and >=4KB"),
            WriterOption::BlockSize(size) => self.block_size = size,
            WriterOption::Concurrency(0) => return Err("concurrency must be at least 1"),
            WriterOption::Concurrency(_) | WriterOption::BetterCompression => {}
            WriterOption::Padding(0) => return Err("s2: padding must be at least 1"),
            WriterOption::Padding(multiple) if multiple > MAX_BLOCK_SIZE => return Err("s2: padding must less than 4MB"),
            WriterOption::Padding(multiple) => self.padding = multiple,
            WriterOption::PaddingSeed(seed) => self.padding_source = StdRng::seed_from_u64(seed),
        }
        Ok(())
    }

    fn check_usable(&self) -> Result<()> {
        if let Some(message) = self.option_error {
            return Err(anyhow!("{message}"));
        }
        if self.closed {
            return Err(anyhow!("s2: Writer is closed"));
        }
        Ok(())
    }

    async fn write_full(&mut self, bytes: &[u8]) -> Result<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            let written = self.sink.write(&bytes[offset..]).await?;
            if written == 0 {
                return Err(anyhow::Error::new(s3lite_errkit::short_write()));
            }
            offset += written;
        }
        self.written += bytes.len() as i64;
        Ok(())
    }

    /// Writes one block (`1..=block_size` bytes) as a chunk: compressed when that is smaller, else stored.
    async fn write_block(&mut self, data: &[u8]) -> Result<()> {
        if !self.wrote_header {
            self.wrote_header = true;
            self.write_full(MAGIC_CHUNK).await?;
        }
        let mut body: Vec<u8> = Vec::new();
        append_uvarint(&mut body, data.len() as u64);
        let compressed = encode_block(&mut body, data);
        let (chunk_type, payload) = if compressed { (CHUNK_TYPE_COMPRESSED_DATA, &body[..]) } else { (CHUNK_TYPE_UNCOMPRESSED_DATA, data) };
        let length = payload.len() + 4;
        let mut chunk: Vec<u8> = Vec::with_capacity(length + SKIPPABLE_FRAME_HEADER);
        chunk.extend_from_slice(&[chunk_type, 0, 0, 0]);
        set_chunk_length(&mut chunk, length);
        chunk.extend_from_slice(&crc(data).to_le_bytes());
        chunk.extend_from_slice(payload);
        // The index entry points at the start of this chunk.
        self.index.add(self.written, self.uncompressed_written);
        self.write_full(&chunk).await?;
        self.uncompressed_written += data.len() as i64;
        Ok(())
    }

    /// Writes `input` as blocks of at most `block_size` bytes (the last one may be shorter).
    async fn write_blocks(&mut self, input: &[u8]) -> Result<()> {
        for block in input.chunks(self.block_size) {
            self.write_block(block).await?;
        }
        Ok(())
    }

    /// Buffers up to a block; the block boundaries follow the reference implementation.
    pub async fn write_from(&mut self, input: &[u8]) -> Result<usize> {
        self.check_usable()?;
        let mut remaining = input;
        // If the input exceeds the buffer, start writing.
        while remaining.len() > self.block_size - self.buffer.len() {
            let taken = if self.buffer.is_empty() {
                // A large write with an empty buffer: compress directly from the input (incl. a short last block).
                self.write_blocks(remaining).await?;
                remaining.len()
            } else {
                let taken = self.block_size - self.buffer.len();
                self.buffer.extend_from_slice(&remaining[..taken]);
                let block = std::mem::take(&mut self.buffer);
                self.write_blocks(&block).await?;
                taken
            };
            remaining = &remaining[taken..];
        }
        // What is left fits into the buffer now.
        self.buffer.extend_from_slice(remaining);
        Ok(input.len())
    }

    /// Compresses everything the source yields (32 KiB per write, like io.Copy) and returns the number of uncompressed
    /// bytes taken.
    pub async fn copy_from<R: AsyncRead + Unpin + ?Sized>(&mut self, source: &mut R) -> Result<i64> {
        let mut buffer = vec![0u8; 32 * 1024];
        let mut total = 0i64;
        loop {
            let length = source.read(&mut buffer).await?;
            if length == 0 {
                return Ok(total);
            }
            self.write_from(&buffer[..length]).await?;
            total += length as i64;
        }
    }

    /// Pads the stream to a multiple of `padding` bytes with a padding chunk of random bytes.
    async fn write_padding(&mut self) -> Result<()> {
        if self.padding <= 1 {
            return Ok(());
        }
        let multiple = self.padding as i64;
        let left_over = self.written % multiple;
        if left_over == 0 {
            return Ok(());
        }
        let mut to_add = multiple - left_over;
        while to_add < SKIPPABLE_FRAME_HEADER as i64 {
            to_add += multiple;
        }
        let mut frame = vec![0u8; to_add as usize];
        frame[0] = CHUNK_TYPE_PADDING;
        let length = frame.len() - SKIPPABLE_FRAME_HEADER;
        set_chunk_length(&mut frame, length);
        self.padding_source.fill_bytes(&mut frame[SKIPPABLE_FRAME_HEADER..]);
        self.write_full(&frame).await
    }

    /// Flushes the buffered block, makes the index (when asked for; it is kept in `index` even if a later write fails)
    /// and pads. The compressed size is unknown (-1) for padded streams.
    async fn write_trailer(&mut self, with_index: bool, index: &mut Vec<u8>) -> Result<()> {
        if !self.buffer.is_empty() {
            let block = std::mem::take(&mut self.buffer);
            self.write_blocks(&block).await?;
        }
        if with_index {
            let compressed_total = if self.padding <= 1 { self.written } else { -1 };
            *index = self.index.append_to(self.uncompressed_written, compressed_total);
        }
        self.write_padding().await
    }

    async fn finish(&mut self, with_index: bool) -> (Vec<u8>, Result<()>) {
        if self.closed {
            return (Vec::new(), Ok(()));
        }
        if let Some(message) = self.option_error {
            self.closed = true;
            return (Vec::new(), Err(anyhow!("{message}")));
        }
        let mut index: Vec<u8> = Vec::new();
        let result = self.write_trailer(with_index, &mut index).await;
        self.closed = true;
        (index, result)
    }

    /// Flushes and closes the writer (the underlying sink is not closed).
    pub async fn close(&mut self) -> Result<()> {
        self.finish(false).await.1
    }

    /// Closes the writer like [`Writer::close`] and returns the index of the stream (it is not part of the stream).
    pub async fn close_index(&mut self) -> (Vec<u8>, Result<()>) {
        self.finish(true).await
    }
}
