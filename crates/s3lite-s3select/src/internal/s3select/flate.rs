//! Port of the inflate half of github.com/klauspost/compress/flate v1.20.4 (inflate.go, dict_decoder.go and the bufio
//! variant of inflate_gen.go) as pgzip uses it for S3 Select: the same state machine, the same read granularity of the
//! input (one byte at a time out of a bufio.Reader) and so the same `CorruptInputError` offsets, the same data flushed
//! before an error, and the same quirks (an empty distance tree keeps the table of the previous block). DOS-83.
use std::io::{BufRead, BufReader, Read};

/// The reader the decoder pulls from: Go's bufio.Reader of pgzip.makeReader.
pub(crate) type Br = BufReader<Box<dyn Read + Send>>;

/// The errors of the decompressor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FErr {
    /// io.EOF
    Eof,
    /// io.ErrUnexpectedEOF
    UnexpectedEof,
    /// flate.CorruptInputError(offset)
    Corrupt(i64),
    /// flate.InternalError
    Internal(&'static str),
    /// an error of the underlying reader
    Io(String),
}

impl std::fmt::Display for FErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FErr::Eof => f.write_str("EOF"),
            FErr::UnexpectedEof => f.write_str("unexpected EOF"),
            FErr::Corrupt(offset) => write!(f, "flate: corrupt input before offset {offset}"),
            FErr::Internal(message) => write!(f, "flate: internal error: {message}"),
            FErr::Io(message) => f.write_str(message),
        }
    }
}

// noEOF: io.EOF becomes io.ErrUnexpectedEOF
fn no_eof(error: FErr) -> FErr {
    if error == FErr::Eof {
        FErr::UnexpectedEof
    } else {
        error
    }
}

/// bufio.Reader.ReadByte
pub(crate) fn read_byte(reader: &mut Br) -> Result<u8, FErr> {
    loop {
        match reader.fill_buf() {
            Ok([]) => return Err(FErr::Eof),
            Ok(buffer) => {
                let byte = buffer[0];
                reader.consume(1);
                return Ok(byte);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(FErr::Io(error.to_string())),
        }
    }
}

/// io.ReadFull: (bytes read, error); io.EOF for nothing read, io.ErrUnexpectedEOF for a short read.
pub(crate) fn read_full(reader: &mut Br, buffer: &mut [u8]) -> (usize, Option<FErr>) {
    let mut n = 0;
    while n < buffer.len() {
        match reader.read(&mut buffer[n..]) {
            Ok(0) => return (n, Some(if n == 0 { FErr::Eof } else { FErr::UnexpectedEof })),
            Ok(k) => n += k,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return (n, Some(FErr::Io(error.to_string()))),
        }
    }
    (n, None)
}

const MAX_NUM_LIT: usize = 286;
const MAX_NUM_DIST: u32 = 30;
const NUM_CODES: usize = 19;
const CHUNK_BITS: u32 = 9;
const NUM_CHUNKS: usize = 1 << CHUNK_BITS;
const COUNT_MASK: u16 = 15;
const VALUE_SHIFT: u32 = 4;
const HIST_SIZE: usize = 32768;
const CODE_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

// (length - 3, extra bits) of the length codes 257..=285
const DEC_CODE_TO_LEN: [(u8, u8); 29] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 1),
    (10, 1),
    (12, 1),
    (14, 1),
    (16, 2),
    (20, 2),
    (24, 2),
    (28, 2),
    (32, 3),
    (40, 3),
    (48, 3),
    (56, 3),
    (64, 4),
    (80, 4),
    (96, 4),
    (112, 4),
    (128, 5),
    (160, 5),
    (192, 5),
    (224, 5),
    (255, 0),
];

/// huffmanDecoder: the table is kept between blocks like Go keeps it.
struct Huff {
    max_read: u32,
    chunks: Box<[u16; NUM_CHUNKS]>,
    links: Vec<Vec<u16>>,
    link_mask: u32,
}

impl Huff {
    fn new() -> Huff {
        Huff {
            max_read: 0,
            chunks: Box::new([0u16; NUM_CHUNKS]),
            links: Vec::new(),
            link_mask: 0,
        }
    }

    fn lookup(&self, bits: u32) -> (u16, u32) {
        let mut chunk = self.chunks[(bits as usize) & (NUM_CHUNKS - 1)];
        let mut n = (chunk & COUNT_MASK) as u32;
        if n > CHUNK_BITS {
            let link = self.links.get((chunk >> VALUE_SHIFT) as usize);
            chunk = link
                .and_then(|link| link.get(((bits >> CHUNK_BITS) & self.link_mask) as usize))
                .copied()
                .unwrap_or(0);
            n = (chunk & COUNT_MASK) as u32;
        }
        (chunk, n)
    }

    // the length counts of the code: (counts, min, max)
    fn count(lengths: &[i32]) -> ([i32; 16], usize, usize) {
        let (mut count, mut min, mut max) = ([0i32; 16], 0usize, 0usize);
        for &n in lengths.iter().filter(|&&n| n != 0) {
            let n = n as usize;
            if min == 0 || n < min {
                min = n;
            }
            max = max.max(n);
            count[n & 15] += 1;
        }
        (count, min, max)
    }

    /// init: false when the code is over-subscribed or incomplete (a single code of length 1 is fine, an empty one
    /// too).
    fn init(&mut self, lengths: &[i32]) -> bool {
        if self.max_read != 0 {
            self.max_read = 0;
            self.link_mask = 0;
        }
        let (count, min, max) = Huff::count(lengths);
        if max == 0 {
            return true;
        }
        let (mut code, mut nextcode) = (0i32, [0i32; 16]);
        for i in min..=max {
            code <<= 1;
            nextcode[i & 15] = code;
            code += count[i & 15];
        }
        if code != 1 << max && !(code == 1 && max == 1) {
            return false;
        }
        self.max_read = min as u32;
        self.chunks.iter_mut().for_each(|chunk| *chunk = 0);
        self.make_links(max, &nextcode);
        self.fill(lengths, &mut nextcode);
        true
    }

    fn make_links(&mut self, max: usize, nextcode: &[i32; 16]) {
        if max as u32 <= CHUNK_BITS {
            self.links.clear();
            return;
        }
        let num_links = 1usize << (max as u32 - CHUNK_BITS);
        self.link_mask = (num_links - 1) as u32;
        let link = (nextcode[CHUNK_BITS as usize + 1] >> 1) as usize;
        self.links.resize_with(NUM_CHUNKS - link, Vec::new);
        for j in link..NUM_CHUNKS {
            let reverse = ((j as u16).reverse_bits() >> (16 - CHUNK_BITS)) as usize;
            let off = j - link;
            self.chunks[reverse] = ((off as u16) << VALUE_SHIFT) | (CHUNK_BITS as u16 + 1);
            self.links[off].resize(num_links, 0);
        }
    }

    fn fill(&mut self, lengths: &[i32], nextcode: &mut [i32; 16]) {
        for (i, &n) in lengths.iter().enumerate().filter(|&(_, &n)| n != 0) {
            let n = n as u32;
            let code = nextcode[n as usize];
            nextcode[n as usize] += 1;
            let chunk = ((i as u16) << VALUE_SHIFT) | n as u16;
            let reverse = ((code as u16).reverse_bits() >> (16 - n)) as usize;
            if n <= CHUNK_BITS {
                (reverse..NUM_CHUNKS)
                    .step_by(1usize << n)
                    .for_each(|off| self.chunks[off] = chunk);
            } else {
                let value = (self.chunks[reverse & (NUM_CHUNKS - 1)] >> VALUE_SHIFT) as usize;
                let linktab = &mut self.links[value];
                let len = linktab.len();
                (reverse >> CHUNK_BITS..len)
                    .step_by(1usize << (n - CHUNK_BITS))
                    .for_each(|off| linktab[off] = chunk);
            }
        }
    }
}

fn fixed_decoder() -> Huff {
    let mut bits = [0i32; 288];
    bits[..144].iter_mut().for_each(|length| *length = 8);
    bits[144..256].iter_mut().for_each(|length| *length = 9);
    bits[256..280].iter_mut().for_each(|length| *length = 7);
    bits[280..].iter_mut().for_each(|length| *length = 8);
    let mut huffman = Huff::new();
    huffman.init(&bits);
    huffman
}

/// dictDecoder: the 32 KiB sliding window.
struct Dict {
    hist: Vec<u8>,
    wr_pos: usize,
    rd_pos: usize,
    full: bool,
}

impl Dict {
    fn new() -> Dict {
        Dict {
            hist: vec![0u8; HIST_SIZE],
            wr_pos: 0,
            rd_pos: 0,
            full: false,
        }
    }

    fn hist_size(&self) -> usize {
        if self.full {
            self.hist.len()
        } else {
            self.wr_pos
        }
    }

    fn avail_read(&self) -> usize {
        self.wr_pos - self.rd_pos
    }

    fn avail_write(&self) -> usize {
        self.hist.len() - self.wr_pos
    }

    fn write_byte(&mut self, byte: u8) {
        self.hist[self.wr_pos] = byte;
        self.wr_pos += 1;
    }

    // the bytes ready to be emitted
    fn read_flush(&mut self) -> Vec<u8> {
        let out = self.hist[self.rd_pos..self.wr_pos].to_vec();
        self.rd_pos = self.wr_pos;
        if self.wr_pos == self.hist.len() {
            self.wr_pos = 0;
            self.rd_pos = 0;
            self.full = true;
        }
        out
    }

    // tryWriteCopy: the short, contiguous case
    fn try_write_copy(&mut self, dist: usize, length: usize) -> usize {
        let (destination, end) = (self.wr_pos, self.wr_pos + length);
        if destination < dist || end > self.hist.len() {
            return 0;
        }
        for i in destination..end {
            self.hist[i] = self.hist[i - dist];
        }
        self.wr_pos = end;
        end - destination
    }

    // writeCopy: wraps around the window; may copy less than asked when the buffer end is reached
    fn write_copy(&mut self, dist: usize, length: usize) -> usize {
        let (base, size) = (self.wr_pos, self.hist.len());
        let end = (base + length).min(size);
        let mut source = if base >= dist { base - dist } else { base + size - dist };
        for destination in base..end {
            self.hist[destination] = self.hist[source];
            source += 1;
            if source == size {
                source = 0;
            }
        }
        self.wr_pos = end;
        end - base
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    CopyData,
    NextBlock,
    Huffman,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Fixed,
    Lit,
    Dist,
}

/// The decompressor (Go: flate.decompressor, default flush mode).
pub(crate) struct Inflate {
    roffset: i64,
    h1: Huff,
    h2: Huff,
    fixed: Huff,
    bits: [i32; MAX_NUM_LIT + MAX_NUM_DIST as usize],
    codebits: [i32; NUM_CODES],
    dict: Dict,
    step: Step,
    step_dict: bool,
    err: Option<FErr>,
    to_read: Vec<u8>,
    to_read_pos: usize,
    use_fixed: bool,
    copy_len: usize,
    copy_dist: usize,
    bit_buffer: u32,
    nb: u32,
    final_: bool,
}

impl Inflate {
    pub fn new() -> Inflate {
        Inflate {
            roffset: 0,
            h1: Huff::new(),
            h2: Huff::new(),
            fixed: fixed_decoder(),
            bits: [0; MAX_NUM_LIT + MAX_NUM_DIST as usize],
            codebits: [0; NUM_CODES],
            dict: Dict::new(),
            step: Step::NextBlock,
            step_dict: false,
            err: None,
            to_read: Vec::new(),
            to_read_pos: 0,
            use_fixed: false,
            copy_len: 0,
            copy_dist: 0,
            bit_buffer: 0,
            nb: 0,
            final_: false,
        }
    }

    /// decompressor.Read: (bytes, error); the sticky error comes along with the last bytes.
    pub fn read(&mut self, reader: &mut Br, out: &mut [u8]) -> (usize, Option<FErr>) {
        loop {
            if self.to_read_pos < self.to_read.len() {
                return self.copy_out(out);
            }
            if self.err.is_some() {
                return (0, self.err.clone());
            }
            self.do_step(reader);
            if self.err.is_some() && self.to_read_pos >= self.to_read.len() {
                let flushed = self.dict.read_flush();
                self.set_to_read(flushed);
            }
        }
    }

    // the decoded bytes that are waiting; the sticky error comes with the last of them
    fn copy_out(&mut self, out: &mut [u8]) -> (usize, Option<FErr>) {
        let n = out.len().min(self.to_read.len() - self.to_read_pos);
        out[..n].copy_from_slice(&self.to_read[self.to_read_pos..self.to_read_pos + n]);
        self.to_read_pos += n;
        let drained = self.to_read_pos == self.to_read.len();
        (n, if drained { self.err.clone() } else { None })
    }

    /// io.ReadFull(decompressor, buf)
    pub(crate) fn read_full(&mut self, reader: &mut Br, buffer: &mut [u8]) -> (usize, Option<FErr>) {
        let (mut n, mut error) = (0, None);
        while n < buffer.len() && error.is_none() {
            let (k, read_error) = self.read(reader, &mut buffer[n..]);
            n += k;
            error = read_error;
        }
        if n >= buffer.len() {
            error = None;
        } else if n > 0 && error == Some(FErr::Eof) {
            error = Some(FErr::UnexpectedEof);
        }
        (n, error)
    }

    /// Resetter.Reset: a new member; the Huffman tables (and with them the quirk of the empty distance tree) are kept.
    pub fn reset(&mut self) {
        let mut fresh = Inflate::new();
        std::mem::swap(&mut fresh.h1, &mut self.h1);
        std::mem::swap(&mut fresh.h2, &mut self.h2);
        *self = fresh;
    }

    fn set_to_read(&mut self, data: Vec<u8>) {
        self.to_read = data;
        self.to_read_pos = 0;
    }

    fn do_step(&mut self, reader: &mut Br) {
        match self.step {
            Step::CopyData => self.copy_data(reader),
            Step::NextBlock => self.next_block(reader),
            Step::Huffman => self.huffman_block(reader),
        }
    }

    fn more_bits(&mut self, reader: &mut Br) -> Result<(), FErr> {
        let byte = read_byte(reader).map_err(no_eof)?;
        self.roffset += 1;
        self.bit_buffer |= (byte as u32) << (self.nb & 31);
        self.nb += 8;
        Ok(())
    }

    fn need_bits(&mut self, reader: &mut Br, n: u32) -> Result<(), FErr> {
        while self.nb < n {
            self.more_bits(reader)?;
        }
        Ok(())
    }

    fn next_block(&mut self, reader: &mut Br) {
        if let Err(error) = self.need_bits(reader, 3) {
            self.err = Some(error);
            return;
        }
        self.final_ = self.bit_buffer & 1 == 1;
        self.bit_buffer >>= 1;
        let typ = self.bit_buffer & 3;
        self.bit_buffer >>= 2;
        self.nb -= 3;
        match typ {
            0 => self.data_block(reader),
            1 => {
                self.use_fixed = true;
                self.huffman_block(reader);
            }
            2 => match self.read_huffman(reader) {
                Ok(()) => {
                    self.use_fixed = false;
                    self.huffman_block(reader);
                }
                Err(error) => self.err = Some(error),
            },
            _ => self.err = Some(FErr::Corrupt(self.roffset)),
        }
    }

    // decode the code length code and the two trees of a dynamic block
    fn read_huffman(&mut self, reader: &mut Br) -> Result<(), FErr> {
        let (nlit, ndist, nclen) = self.read_counts(reader)?;
        for (i, &code) in CODE_ORDER.iter().enumerate() {
            let length = if i < nclen { self.take_bits(reader, 3)? as i32 } else { 0 };
            self.codebits[code] = length;
        }
        if !self.h1.init(&self.codebits) {
            return Err(FErr::Corrupt(self.roffset));
        }
        self.read_lengths(reader, nlit, ndist)?;
        let (lit, dist) = (self.bits[..nlit].to_vec(), self.bits[nlit..nlit + ndist].to_vec());
        if !self.h1.init(&lit) || !self.h2.init(&dist) {
            return Err(FErr::Corrupt(self.roffset));
        }
        self.h1.max_read = self.h1.max_read.max(self.bits[256] as u32);
        if !self.final_ {
            self.h1.max_read += 10;
        }
        Ok(())
    }

    // HLIT, HDIST and HCLEN of a dynamic block: (literal codes, distance codes, code length codes)
    fn read_counts(&mut self, reader: &mut Br) -> Result<(usize, usize, usize), FErr> {
        self.need_bits(reader, 14)?;
        let nlit = (self.bit_buffer & 0x1F) as usize + 257;
        if nlit > MAX_NUM_LIT {
            return Err(FErr::Corrupt(self.roffset));
        }
        let ndist = ((self.bit_buffer >> 5) & 0x1F) as usize + 1;
        if ndist as u32 > MAX_NUM_DIST {
            return Err(FErr::Corrupt(self.roffset));
        }
        let nclen = ((self.bit_buffer >> 10) & 0xF) as usize + 4;
        self.bit_buffer >>= 14;
        self.nb -= 14;
        Ok((nlit, ndist, nclen))
    }

    // n bits (n <= 13) out of the bit buffer, reading what is missing
    fn take_bits(&mut self, reader: &mut Br, n: u32) -> Result<u32, FErr> {
        self.need_bits(reader, n)?;
        let bits = self.bit_buffer & ((1u32 << n) - 1);
        self.bit_buffer >>= n;
        self.nb -= n;
        Ok(bits)
    }

    // HLIT + 257 and HDIST + 1 code lengths with the code length code
    fn read_lengths(&mut self, reader: &mut Br, nlit: usize, ndist: usize) -> Result<(), FErr> {
        let n = nlit + ndist;
        let mut i = 0;
        while i < n {
            let x = self.huff_sym(reader, Which::Lit)?;
            if x < 16 {
                self.bits[i] = x as i32;
                i += 1;
                continue;
            }
            let (rep, nb, value) = match x {
                16 if i == 0 => return Err(FErr::Corrupt(self.roffset)),
                16 => (3, 2, self.bits[i - 1]),
                17 => (3, 3, 0),
                18 => (11, 7, 0),
                _ => return Err(FErr::Internal("unexpected length code")),
            };
            let rep = rep + self.take_bits(reader, nb)? as usize;
            if i + rep > n {
                return Err(FErr::Corrupt(self.roffset));
            }
            self.bits[i..i + rep].iter_mut().for_each(|length| *length = value);
            i += rep;
        }
        Ok(())
    }

    // huffSym: the next symbol of the decoder `which` (h1 doubles as the code length code while the tables are read)
    fn huff_sym(&mut self, reader: &mut Br, which: Which) -> Result<usize, FErr> {
        let mut n = self.decoder(which).max_read;
        loop {
            self.need_bits(reader, n)?;
            let (chunk, cn) = self.decoder(which).lookup(self.bit_buffer);
            n = cn;
            if n <= self.nb {
                return self.take_symbol(chunk, n);
            }
        }
    }

    // the symbol of a chunk of `n` bits that is complete; a chunk of no bits is a code that does not exist
    fn take_symbol(&mut self, chunk: u16, n: u32) -> Result<usize, FErr> {
        if n == 0 {
            return Err(FErr::Corrupt(self.roffset));
        }
        self.bit_buffer >>= n;
        self.nb -= n;
        Ok((chunk >> VALUE_SHIFT) as usize)
    }

    fn decoder(&self, w: Which) -> &Huff {
        match w {
            Which::Fixed => &self.fixed,
            Which::Lit => &self.h1,
            Which::Dist => &self.h2,
        }
    }

    // a stored block
    fn data_block(&mut self, reader: &mut Br) {
        let left = self.nb & 7;
        self.nb -= left;
        self.bit_buffer >>= left;
        let off_bytes = (self.nb >> 3) as usize;
        let mut buffer = self.bit_buffer.to_le_bytes();
        self.roffset += off_bytes as i64;
        self.nb = 0;
        self.bit_buffer = 0;
        let (nr, error) = read_full(reader, &mut buffer[off_bytes..4]);
        self.roffset += nr as i64;
        if let Some(error) = error {
            self.err = Some(no_eof(error));
            return;
        }
        let n = u16::from_le_bytes([buffer[0], buffer[1]]);
        let nn = u16::from_le_bytes([buffer[2], buffer[3]]);
        if nn != !n {
            self.err = Some(FErr::Corrupt(self.roffset));
            return;
        }
        if n == 0 {
            let flushed = self.dict.read_flush();
            self.set_to_read(flushed);
            self.finish_block();
            return;
        }
        self.copy_len = n as usize;
        self.copy_data(reader);
    }

    // copyData: stored bytes from the input into the window
    fn copy_data(&mut self, reader: &mut Br) {
        let end = self.dict.hist.len().min(self.dict.wr_pos + self.copy_len);
        let start = self.dict.wr_pos;
        let (count, error) = read_full(reader, &mut self.dict.hist[start..end]);
        self.roffset += count as i64;
        self.copy_len -= count;
        self.dict.wr_pos += count;
        if let Some(error) = error {
            self.err = Some(no_eof(error));
            return;
        }
        if self.dict.avail_write() == 0 || self.copy_len > 0 {
            let flushed = self.dict.read_flush();
            self.set_to_read(flushed);
            self.step = Step::CopyData;
            return;
        }
        self.finish_block();
    }

    fn finish_block(&mut self) {
        if self.final_ {
            if self.dict.avail_read() > 0 {
                let flushed = self.dict.read_flush();
                self.set_to_read(flushed);
            }
            self.err = Some(FErr::Eof);
        }
        self.step = Step::NextBlock;
    }

    // huffmanBlock: literals and (length, distance) pairs until the end of the block or a full window
    fn huffman_block(&mut self, reader: &mut Br) {
        self.step = Step::Huffman;
        if self.step_dict && !self.copy_history() {
            return;
        }
        while self.next_symbol(reader) {}
    }

    // one more literal or match; false when the step has to return (a flush, the end of the block, an error)
    fn next_symbol(&mut self, reader: &mut Br) -> bool {
        match self.read_symbol(reader) {
            Ok(more) => more,
            Err(error) => {
                self.err = Some(error);
                false
            }
        }
    }

    // one literal or match; Ok(true) goes on, Ok(false) means the step has to return (flush or end of block)
    fn read_symbol(&mut self, reader: &mut Br) -> Result<bool, FErr> {
        let hl = if self.use_fixed { Which::Fixed } else { Which::Lit };
        let symbol = self.huff_sym(reader, hl)?;
        if symbol < 256 {
            self.dict.write_byte(symbol as u8);
            if self.dict.avail_write() == 0 {
                let f = self.dict.read_flush();
                self.set_to_read(f);
                self.step_dict = false;
                return Ok(false);
            }
            return Ok(true);
        }
        if symbol == 256 {
            self.finish_block();
            return Ok(false);
        }
        let length = self.read_length(reader, symbol)?;
        let dist = self.read_dist(reader)?;
        if dist as usize > self.dict.hist_size() {
            return Err(FErr::Corrupt(self.roffset));
        }
        self.copy_len = length;
        self.copy_dist = dist as usize;
        if !self.copy_history() {
            return Ok(false);
        }
        Ok(true)
    }

    // copyHistory: Ok(true) when the copy is done, false when the window is full (the step is resumed with the copy)
    fn copy_history(&mut self) -> bool {
        let mut count = self.dict.try_write_copy(self.copy_dist, self.copy_len);
        if count == 0 {
            count = self.dict.write_copy(self.copy_dist, self.copy_len);
        }
        self.copy_len -= count;
        if self.dict.avail_write() == 0 || self.copy_len > 0 {
            let flushed = self.dict.read_flush();
            self.set_to_read(flushed);
            self.step_dict = true;
            return false;
        }
        true
    }

    // the match length of the symbol v (> 256)
    fn read_length(&mut self, reader: &mut Br, symbol: usize) -> Result<usize, FErr> {
        if symbol < 265 {
            return Ok(symbol - (257 - 3));
        }
        if symbol >= MAX_NUM_LIT {
            return Err(FErr::Corrupt(self.roffset));
        }
        let (len, extra) = DEC_CODE_TO_LEN[symbol - 257];
        let extra_value = self.take_bits(reader, extra as u32)?;
        Ok(len as usize + 3 + extra_value as usize)
    }

    // the match distance
    fn read_dist(&mut self, reader: &mut Br) -> Result<u32, FErr> {
        let dist = if self.use_fixed {
            self.need_bits(reader, 5)?;
            let code = ((self.bit_buffer & 0x1F) << 3) as u8;
            self.bit_buffer >>= 5;
            self.nb -= 5;
            code.reverse_bits() as u32
        } else {
            self.huff_sym(reader, Which::Dist)? as u32
        };
        if dist < 4 {
            return Ok(dist + 1);
        }
        if dist >= MAX_NUM_DIST {
            return Err(FErr::Corrupt(self.roffset));
        }
        let nb = (dist - 2) >> 1;
        let extra = (dist & 1) << nb;
        let bits = self.take_bits(reader, nb)?;
        Ok((1u32 << (nb + 1)) + 1 + (extra | bits))
    }
}
