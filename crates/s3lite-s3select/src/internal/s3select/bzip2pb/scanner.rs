//! github.com/cosnicolaou/pbzip2 scanner.go: splits a bzip2 stream into compressed blocks by searching the (bit
//! aligned) block magic in a window of 930720 bytes, validates the stream header and recognises the trailers of the
//! streams in between. DOS-83.
use super::bitstream::{self, BLOCK_MAGIC, EOS_MAGIC, FILE_MAGIC};
use std::io::Read;

const MAX_PREAMBLE: usize = 30 * 1024;
const LOOKAHEAD: usize = 9 * 100 * 1000 + MAX_PREAMBLE;

/// CompressedBlock
#[derive(Clone, Default)]
pub(crate) struct CompressedBlock {
    pub data: Vec<u8>,
    pub bit_offset: usize,
    pub size_in_bits: i64,
    pub crc: u32,
    pub stream_block_size: usize,
    pub eos: bool,
    pub stream_crc: u32,
}

/// parseHeader: the block size of a stream header
fn parse_header(buffer: &[u8]) -> Result<usize, String> {
    if buffer[0..2] != FILE_MAGIC {
        return Err(format!("wrong file magic: {:02x}{:02x}", buffer[0], buffer[1]));
    }
    if buffer[2] != b'h' {
        return Err(format!("wrong version: {}", buffer[2] as char));
    }
    if !(b'0'..=b'9').contains(&buffer[3]) {
        return Err(format!("bad block size: {}", buffer[3] as char));
    }
    Ok(100 * 1000 * (buffer[3] - b'0') as usize)
}

// readCRC: the 32 bits after `shift` bits of the block
fn read_crc(block: &[u8], shift: usize) -> u32 {
    // (a block was found by its magic of 6 bytes, the end of the input by its trailer of 10)
    let mut temporary = [0u8; 5];
    temporary.copy_from_slice(&block[..5]);
    for _ in shift..8 {
        bitstream::shift_right(&mut temporary);
    }
    u32::from_be_bytes([temporary[1], temporary[2], temporary[3], temporary[4]])
}

// trimEmptyFile: an empty stream (header, EOS magic, zero CRC) at the end of the buffer is cut off
fn trim_empty_file(buffer: &[u8]) -> Option<&[u8]> {
    let (trailer, size, offset) = bitstream::find_trailing_magic_and_crc(buffer, &EOS_MAGIC);
    if size != 10 || trailer != [0, 0, 0, 0] {
        return None;
    }
    let off = 14 + usize::from(offset > 0);
    let length = buffer.len();
    if length < off || parse_header(&buffer[length - off..]).is_err() {
        return None;
    }
    Some(&buffer[..length - off])
}

fn trim_trailing_empty_files(mut buffer: &[u8]) -> (&[u8], usize) {
    let mut n = 0;
    while let Some(trimmed) = trim_empty_file(buffer) {
        buffer = trimmed;
        n += 1;
    }
    (buffer, n)
}

/// handleSkippedEOS: (new block size, previous stream CRC, consumed, trailer offset) when an end of stream was skipped
fn handle_skipped_eos(buffer: &[u8], byte_offset: usize) -> Option<(usize, u32, usize, i64)> {
    if byte_offset <= 4 {
        return None;
    }
    let length = buffer.len();
    let new_size = parse_header(&buffer[length - 4..]).ok()?;
    let (trimmed, n) = trim_trailing_empty_files(&buffer[..length - 4]);
    let (trailer, size, offset) = bitstream::find_trailing_magic_and_crc(trimmed, &EOS_MAGIC);
    if size != 10 {
        return None;
    }
    let prev_crc = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    Some((
        new_size,
        prev_crc,
        4 + size as usize + n * 14 + usize::from(offset > 0),
        offset,
    ))
}

/// Scanner
pub(crate) struct Scanner<R: Read> {
    rd: R,
    // bufio.Reader of the data after the header: the unread part is buf[start..]
    buf: Vec<u8>,
    start: usize,
    src_eof: bool,
    header_done: bool,
    pub err: Option<String>,
    pub block: CompressedBlock,
    prev_bit_offset: usize,
    first: bool,
    done: bool,
    stream_block_size: usize,
}

impl<R: Read> Scanner<R> {
    pub fn new(reader: R) -> Scanner<R> {
        Scanner {
            rd: reader,
            buf: Vec::new(),
            start: 0,
            src_eof: false,
            header_done: false,
            err: None,
            block: CompressedBlock::default(),
            prev_bit_offset: 0,
            first: true,
            done: false,
            stream_block_size: 0,
        }
    }

    // scanHeader: the 4 bytes of the header come from one read of the source
    fn scan_header(&mut self) -> bool {
        let mut header = [0u8; 4];
        let n = match self.rd.read(&mut header) {
            Ok(0) => {
                self.err = Some("failed to read stream header: EOF".to_string());
                return false;
            }
            Ok(n) => n,
            Err(error) => {
                self.err = Some(format!("failed to read stream header: {error}"));
                return false;
            }
        };
        if n != 4 {
            self.err = Some(format!("stream header is too small: {n}"));
            return false;
        }
        match parse_header(&header) {
            Ok(size) => self.stream_block_size = size,
            Err(error) => {
                self.err = Some(error);
                return false;
            }
        }
        self.header_done = true;
        true
    }

    // bufio.Reader.Peek(LOOKAHEAD): fills the window; false for an error other than the end of the input
    fn fill(&mut self) -> bool {
        if self.start > 0 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        while self.buf.len() < LOOKAHEAD && !self.src_eof {
            let old = self.buf.len();
            self.buf.resize(LOOKAHEAD, 0);
            match self.rd.read(&mut self.buf[old..]) {
                Ok(0) => {
                    self.buf.truncate(old);
                    self.src_eof = true;
                }
                Ok(n) => self.buf.truncate(old + n),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => self.buf.truncate(old),
                Err(error) => {
                    self.buf.truncate(old);
                    self.err = Some(error.to_string());
                    return false;
                }
            }
        }
        true
    }

    // `eos` is the stream CRC of the trailer when the block is the last one of a stream
    fn init_block(&mut self, buffer: &[u8], eos: Option<u32>, size: usize, size_in_bits: i64) {
        self.block = CompressedBlock {
            eos: eos.is_some(),
            ..Default::default()
        };
        if size > 0 {
            self.block.data = buffer[..size].to_vec();
            self.block.crc = read_crc(buffer, self.prev_bit_offset);
        }
        self.block.bit_offset = self.prev_bit_offset;
        self.block.size_in_bits = size_in_bits;
        self.block.stream_block_size = self.stream_block_size;
        self.block.stream_crc = eos.unwrap_or(0);
    }

    // handleEOF: the last block of the input and the trailer
    fn handle_eof(&mut self, buffer: &[u8]) -> bool {
        let (trailer, size, offset) = bitstream::find_trailing_magic_and_crc(buffer, &EOS_MAGIC);
        if size != 10 {
            self.err = Some("failed to find trailer".to_string());
            return false;
        }
        let sz_bytes = buffer.len() - size as usize;
        let mut sz_bits = sz_bytes as i64 * 8;
        if offset > 0 {
            sz_bits += -8 + offset;
        }
        sz_bits -= self.prev_bit_offset as i64;
        let crc = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        self.init_block(buffer, Some(crc), sz_bytes, sz_bits);
        self.done = true;
        true
    }

    // skippedEOS: the block magic found follows an end of stream and a new header
    fn skipped_eos(&mut self, buffer: &[u8], byte_offset: usize, bit_offset: usize) -> bool {
        let Some((new_size, prev_crc, consumed, trailer_offset)) = handle_skipped_eos(&buffer[..byte_offset], byte_offset)
        else {
            return false;
        };
        let sz_bits = (byte_offset as i64 - consumed as i64) * 8 + trailer_offset - self.prev_bit_offset as i64;
        let mut sz_bytes = (sz_bits / 8) as usize;
        if sz_bits % 8 != 0 {
            sz_bytes += 1;
        }
        if self.prev_bit_offset > 0 {
            sz_bytes += 1;
        }
        self.init_block(buffer, Some(prev_crc), sz_bytes, sz_bits);
        self.stream_block_size = new_size;
        self.prev_bit_offset = bit_offset;
        self.start += byte_offset + BLOCK_MAGIC.len();
        true
    }

    /// Scan: true if there is a block.
    pub(crate) fn scan(&mut self) -> bool {
        if self.err.is_some() || self.done {
            return false;
        }
        if self.first && !self.scan_header() {
            return false;
        }
        let ok = self.scan_block();
        self.first = false;
        ok
    }

    fn scan_block(&mut self) -> bool {
        if !self.fill() {
            return false;
        }
        let eof = self.buf.len() < LOOKAHEAD;
        if self.first && self.buf.starts_with(&BLOCK_MAGIC) {
            self.start = BLOCK_MAGIC.len();
            self.block.bit_offset = 0;
            self.prev_bit_offset = 0;
        }
        let window = self.buf[self.start..].to_vec();
        match bitstream::scan(&window) {
            (-1, _) => self.no_magic(&window, eof),
            (byte_offset, bit_offset) => self.found_magic(&window, byte_offset as usize, bit_offset as usize),
        }
    }

    // no block magic in the window: the end of the input holds the last block, else the window is too small
    fn no_magic(&mut self, window: &[u8], eof: bool) -> bool {
        if !eof {
            let message = format!(
                "failed to find next block within expected max buffer size of {LOOKAHEAD}"
            );
            self.err = Some(message);
            return false;
        }
        let (trimmed, _) = trim_trailing_empty_files(window);
        self.handle_eof(trimmed)
    }

    // the block magic at (byte_offset, bit_offset) ends the block that is scanned
    fn found_magic(&mut self, window: &[u8], byte_offset: usize, bit_offset: usize) -> bool {
        if bit_offset == 0 && self.skipped_eos(window, byte_offset, bit_offset) {
            return true;
        }
        let size = byte_offset + usize::from(bit_offset > 0);
        let bits = (byte_offset * 8 + bit_offset) as i64 - self.prev_bit_offset as i64;
        self.init_block(window, None, size, bits);
        self.prev_bit_offset = bit_offset;
        self.start += byte_offset + BLOCK_MAGIC.len();
        true
    }
}
