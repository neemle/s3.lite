//! The push parser of the S2 / Snappy stream framing: bytes go in, decoded chunks come out.
use crate::block::{decode_value, decoded_len};
use crate::format::{
    chunk_length, crc, err_corrupt, err_crc, err_unsupported, CHUNK_TYPE_COMPRESSED_DATA, CHUNK_TYPE_STREAM_IDENTIFIER, CHUNK_TYPE_UNCOMPRESSED_DATA, MAGIC_BODY,
    MAGIC_BODY_SNAPPY, MAX_BLOCK_SIZE, MAX_SNAPPY_BLOCK_SIZE, SKIPPABLE_FRAME_HEADER,
};
use anyhow::{anyhow, Result};
use std::ops::ControlFlow;

/// An option of a stream reader.
#[derive(Debug, Clone)]
pub enum ReaderOption {
    MaxBlockSize(usize),
    IgnoreStreamIdentifier,
}

/// Limits the decoded size of one block (the default and the maximum is 4 MiB).
pub fn reader_max_block_size(size: usize) -> ReaderOption {
    ReaderOption::MaxBlockSize(size)
}

/// Accepts a stream that does not start with the stream identifier (a reader that starts in the middle of a stream).
pub fn reader_ignore_stream_identifier() -> ReaderOption {
    ReaderOption::IgnoreStreamIdentifier
}

/// What the decoder has for the reader next.
pub(crate) enum Step {
    Data(Vec<u8>),
    NeedMore,
    Done,
}

pub(crate) struct Decoder {
    buffer: Vec<u8>,
    position: usize,
    seen_identifier: bool,
    ignore_identifier: bool,
    max_block: usize,
    /// Uncompressed bytes still to be skipped; whole blocks are skipped without decoding.
    pub(crate) skip: i64,
    /// The stream identifier announced the Snappy variant (64KiB blocks, no S2 extensions).
    snappy_frame: bool,
    option_error: Option<&'static str>,
}

impl Decoder {
    pub(crate) fn new(options: &[ReaderOption]) -> Decoder {
        let mut decoder = Decoder {
            buffer: Vec::new(),
            position: 0,
            seen_identifier: false,
            ignore_identifier: false,
            max_block: MAX_BLOCK_SIZE,
            skip: 0,
            snappy_frame: false,
            option_error: None,
        };
        for option in options {
            match option {
                ReaderOption::MaxBlockSize(size) if *size > MAX_BLOCK_SIZE || *size == 0 => {
                    decoder.option_error = Some("s2: block size too large. Must be <= 4MB and > 0");
                    return decoder;
                }
                ReaderOption::MaxBlockSize(size) => decoder.max_block = *size,
                ReaderOption::IgnoreStreamIdentifier => decoder.ignore_identifier = true,
            }
        }
        decoder
    }

    /// Appends input; the chunks that were consumed are dropped first.
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.buffer.drain(..self.position);
        self.position = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// The bytes to read from the source for the next step: what is missing of the chunk header or of the chunk body, the
    /// way Reader.readFull asks the source for them (nothing is read ahead). Only meaningful after `next` asked for more.
    pub(crate) fn need(&self) -> usize {
        let available = self.buffer.len() - self.position;
        if available < SKIPPABLE_FRAME_HEADER {
            return SKIPPABLE_FRAME_HEADER - available;
        }
        SKIPPABLE_FRAME_HEADER + chunk_length(&self.buffer[self.position..]) - available
    }

    /// The step for a header or body that is cut short: a clean end of the stream (only at a chunk boundary), the corrupt
    /// stream when the source ended inside a chunk, else more input is needed.
    fn short_input(ended: bool, at_boundary: bool) -> Result<Step> {
        match (ended, at_boundary) {
            (false, _) => Ok(Step::NeedMore),
            (true, true) => Ok(Step::Done),
            (true, false) => Err(err_corrupt()),
        }
    }

    /// The next chunk header (type, body length) once header and body are complete; `Break` carries the step to report
    /// instead (more input needed, or the clean end of the stream). Like Reader.readFull: a cut header or body is a
    /// corrupt stream (io.ErrUnexpectedEOF is turned into it), a clean end io.EOF.
    fn peek_chunk(&self, ended: bool) -> Result<ControlFlow<Step, (u8, usize)>> {
        let available = self.buffer.len() - self.position;
        if available < SKIPPABLE_FRAME_HEADER {
            return Self::short_input(ended, available == 0).map(ControlFlow::Break);
        }
        let header = &self.buffer[self.position..];
        let chunk_type = header[0];
        let length = chunk_length(header);
        // the first chunk has to be the stream identifier: decided on the chunk type, before the body is read
        if !self.seen_identifier && !self.ignore_identifier && chunk_type != CHUNK_TYPE_STREAM_IDENTIFIER {
            return Err(err_corrupt());
        }
        if available < SKIPPABLE_FRAME_HEADER + length {
            return Self::short_input(ended, false).map(ControlFlow::Break);
        }
        Ok(ControlFlow::Continue((chunk_type, length)))
    }

    /// A compressed or uncompressed data chunk with its body at `body_start..body_end`: the decoded data, or None when the
    /// chunk is skipped or empty.
    fn data_chunk(&mut self, chunk_type: u8, body_start: usize, body_end: usize) -> Result<Option<Step>> {
        if body_end - body_start < 4 {
            return Err(err_corrupt());
        }
        let expected_crc = u32::from_le_bytes([self.buffer[body_start], self.buffer[body_start + 1], self.buffer[body_start + 2], self.buffer[body_start + 3]]);
        let payload = &self.buffer[body_start + 4..body_end];
        let compressed = chunk_type == CHUNK_TYPE_COMPRESSED_DATA;
        let length = if compressed { decoded_len(payload)?.0 } else { payload.len() };
        if length > self.max_block || (self.snappy_frame && length > MAX_SNAPPY_BLOCK_SIZE) {
            return Err(err_corrupt());
        }
        if self.skip > 0 && length as i64 <= self.skip {
            // Skip the whole block without decoding it.
            self.skip -= length as i64;
            self.seen_identifier = true;
            return Ok(None);
        }
        let data: Vec<u8> = if compressed { decode_value(payload)? } else { payload.to_vec() };
        if crc(&data) != expected_crc {
            return Err(err_crc());
        }
        self.seen_identifier = true;
        Ok((!data.is_empty()).then_some(Step::Data(data)))
    }

    /// A stream identifier chunk with its body at `body_start..body_end`: S2 or Snappy framing.
    fn stream_identifier(&mut self, body_start: usize, body_end: usize) -> Result<()> {
        let body = &self.buffer[body_start..body_end];
        let snappy = body == MAGIC_BODY_SNAPPY;
        if body != MAGIC_BODY && !snappy {
            return Err(err_corrupt());
        }
        self.snappy_frame = snappy;
        self.seen_identifier = true;
        Ok(())
    }

    /// A whole chunk with its body at `body_start..body_end`: the step it ends in, None when the chunk is skipped.
    fn chunk_step(&mut self, chunk_type: u8, body_start: usize, body_end: usize) -> Result<Option<Step>> {
        match chunk_type {
            CHUNK_TYPE_COMPRESSED_DATA | CHUNK_TYPE_UNCOMPRESSED_DATA => self.data_chunk(chunk_type, body_start, body_end),
            CHUNK_TYPE_STREAM_IDENTIFIER => self.stream_identifier(body_start, body_end).map(|()| None),
            // 0x02-0x7f is a reserved unskippable chunk; skippable ones (padding, index, user chunks) are ignored.
            0x02..=0x7f => Err(err_unsupported()),
            _ => Ok(None),
        }
    }

    /// The next step of the stream; `ended` says the source has no more input.
    pub(crate) fn next(&mut self, ended: bool) -> Result<Step> {
        if let Some(message) = self.option_error {
            return Err(anyhow!("{message}"));
        }
        loop {
            let (chunk_type, length) = match self.peek_chunk(ended)? {
                ControlFlow::Break(step) => return Ok(step),
                ControlFlow::Continue(chunk) => chunk,
            };
            let body_start = self.position + SKIPPABLE_FRAME_HEADER;
            let body_end = body_start + length;
            self.position = body_end;
            if let Some(step) = self.chunk_step(chunk_type, body_start, body_end)? {
                return Ok(step);
            }
        }
    }
}
