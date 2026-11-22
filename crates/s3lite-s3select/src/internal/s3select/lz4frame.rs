//! The LZ4 frame reader of S3 Select: a port of github.com/pierrec/lz4/v4 (reader.go, internal/lz4stream,
//! internal/xxh32 and the portable block decoder) in its non concurrent mode, the way progress.go uses it. The reader
//! fills the caller's buffer across blocks, reads its source in the small pieces the Go code does (a block at a time,
//! no read ahead), words every error like the Go code (checksum errors print both sums) and keeps the state machine
//! whose sticky error reads "newState: ..." / "...[readState]". DOS-83.
use super::comperr::CompErr;
use std::io::Read;

const MAGIC: u32 = 0x184D2204;
const SKIP_MAGIC: u32 = 0x184D2A50;
const MAGIC_LEGACY: u32 = 0x184C2102;
const LEGACY_BLOCK: usize = 8 << 20;
const LEGACY_BOUND: usize = LEGACY_BLOCK + LEGACY_BLOCK / 255 + 16;
const DESCRIPTOR_RESERVED: u16 = 1 << 1 | 0xF << 8 | 1 << 15;

// lz4errors
const ERR_INVALID_SOURCE: &str = "lz4: invalid source or destination buffer too short";
const ERR_BAD_MAGIC: &str = "lz4: bad magic number";
const ERR_HEADER_CHECKSUM: &str = "lz4: invalid header checksum";
const ERR_BLOCK_CHECKSUM: &str = "lz4: invalid block checksum";
const ERR_FRAME_CHECKSUM: &str = "lz4: invalid frame checksum";
const ERR_BLOCK_SIZE: &str = "lz4: invalid block size";
const ERR_DESCRIPTOR: &str = "lz4: invalid or unsupported frame descriptor";
const ERR_CONTENT_SIZE: &str = "lz4: content size mismatch";

// the errors the select classifier lists (select.go) carry the sentinel identity, the rest are plain
fn listed(text: String) -> CompErr {
    CompErr::Listed(text)
}

fn plain(text: String) -> CompErr {
    CompErr::Other(text)
}

// Go's io.ErrUnexpectedEOF for an end of input where more is needed
fn unexpected_eof(error: CompErr) -> CompErr {
    if error == CompErr::Eof {
        CompErr::UnexpectedEof
    } else {
        error
    }
}

/// XXH32 with seed 0 (internal/xxh32).
#[derive(Clone)]
pub(crate) struct Xxh32 {
    state: [u32; 4],
    total: u64,
    buf: [u8; 16],
    used: usize,
}

const P1: u32 = 2654435761;
const P2: u32 = 2246822519;
const P3: u32 = 3266489917;
const P4: u32 = 668265263;
const P5: u32 = 374761393;

fn round(accumulator: u32, w: u32) -> u32 {
    accumulator.wrapping_add(w.wrapping_mul(P2)).rotate_left(13).wrapping_mul(P1)
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

impl Xxh32 {
    pub fn new() -> Xxh32 {
        Xxh32 {
            state: [P1.wrapping_add(P2), P2, 0, 0u32.wrapping_sub(P1)],
            total: 0,
            buf: [0; 16],
            used: 0,
        }
    }

    pub fn write(&mut self, mut input: &[u8]) {
        self.total += input.len() as u64;
        if self.used + input.len() < 16 {
            self.buf[self.used..self.used + input.len()].copy_from_slice(input);
            self.used += input.len();
            return;
        }
        if self.used > 0 {
            let room = 16 - self.used;
            self.buf[self.used..].copy_from_slice(&input[..room]);
            let buffered = self.buf;
            self.block(&buffered);
            input = &input[room..];
            self.used = 0;
        }
        while input.len() >= 16 {
            self.block(&input[..16]);
            input = &input[16..];
        }
        self.buf[..input.len()].copy_from_slice(input);
        self.used = input.len();
    }

    fn block(&mut self, bytes: &[u8]) {
        for i in 0..4 {
            self.state[i] = round(self.state[i], word(&bytes[i * 4..]));
        }
    }

    pub(crate) fn sum32(&self) -> u32 {
        let state = &self.state;
        let lanes = state[0].rotate_left(1).wrapping_add(state[1].rotate_left(7));
        let lanes = lanes
            .wrapping_add(state[2].rotate_left(12))
            .wrapping_add(state[3].rotate_left(18));
        let hash = (self.total as u32).wrapping_add(if self.total >= 16 { lanes } else { P5 });
        avalanche(mix_tail(hash, &self.buf[..self.used]))
    }
}

// the 4 byte words and the single bytes that are left
fn mix_tail(mut hash: u32, tail: &[u8]) -> u32 {
    let words = tail.len() / 4;
    for i in 0..words {
        hash = hash
            .wrapping_add(word(&tail[i * 4..]).wrapping_mul(P3))
            .rotate_left(17)
            .wrapping_mul(P4);
    }
    for &byte in &tail[words * 4..] {
        hash = hash
            .wrapping_add((byte as u32).wrapping_mul(P5))
            .rotate_left(11)
            .wrapping_mul(P1);
    }
    hash
}

fn avalanche(mut hash: u32) -> u32 {
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(P2);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(P3);
    hash ^ (hash >> 16)
}

/// xxh32.ChecksumZero
pub(crate) fn checksum_zero(bytes: &[u8]) -> u32 {
    let mut x = Xxh32::new();
    x.write(bytes);
    x.sum32()
}

// lz4block.decodeBlock: Err(()) for every kind of damage (hasError)
fn decode_block(source: &[u8], destination: &mut [u8], dict: &[u8]) -> Result<usize, ()> {
    // (the caller does not decode an empty block)
    let (mut si, mut di) = (0usize, 0usize);
    while si < source.len() {
        let token = source[si] as usize;
        si += 1;
        let lit = read_len(source, &mut si, token >> 4)?;
        if si + lit > source.len() || di + lit > destination.len() {
            return Err(());
        }
        destination[di..di + lit].copy_from_slice(&source[si..si + lit]);
        (si, di) = (si + lit, di + lit);
        if si == source.len() && token & 0xF == 0 {
            break;
        }
        let offset = source
            .get(si..si + 2)
            .map(|offset| u16::from_le_bytes([offset[0], offset[1]]) as usize)
            .filter(|&offset| offset != 0)
            .ok_or(())?;
        si += 2;
        let mlen = read_len(source, &mut si, token & 0xF)? + 4;
        di = copy_match(destination, dict, di, offset, mlen)?;
    }
    Ok(di)
}

// a length with the 0xF continuation bytes
fn read_len(source: &[u8], si: &mut usize, base: usize) -> Result<usize, ()> {
    let mut length = base;
    if base == 0xF {
        loop {
            let x = *source.get(*si).ok_or(())? as usize;
            *si += 1;
            length += x;
            if x != 0xFF {
                break;
            }
        }
    }
    Ok(length)
}

// the match copy, with the first part possibly in the dictionary
fn copy_match(destination: &mut [u8], dict: &[u8], mut di: usize, offset: usize, mut mlen: usize) -> Result<usize, ()> {
    if di + mlen > destination.len() {
        return Err(());
    }
    if di < offset {
        let from = (dict.len() + di).checked_sub(offset).ok_or(())?;
        let n = mlen.min(dict.len() - from);
        destination[di..di + n].copy_from_slice(&dict[from..from + n]);
        di += n;
        mlen -= n;
        // (what is left of the match starts at the offset: the dictionary was copied up to it)
        if mlen == 0 {
            return Ok(di);
        }
    }
    for _ in 0..mlen {
        destination[di] = destination[di - offset];
        di += 1;
    }
    Ok(di)
}

// the frame
struct Frame {
    magic: u32,
    flags: u16,
    content_size: u64,
    checksum: Xxh32,
    size: u64,
}

impl Frame {
    fn content_checksum(&self) -> bool {
        self.flags >> 2 & 1 != 0
    }

    fn has_size(&self) -> bool {
        self.flags >> 3 & 1 != 0
    }

    fn block_checksum(&self) -> bool {
        self.flags >> 4 & 1 != 0
    }

    fn independent(&self) -> bool {
        self.flags >> 5 & 1 != 0
    }

    fn legacy(&self) -> bool {
        self.magic == MAGIC_LEGACY
    }

    // the uncompressed block size of the frame; legacy frames have no descriptor and use 8 MiB
    fn block_size(&self) -> usize {
        if self.legacy() {
            return LEGACY_BLOCK;
        }
        match self.flags >> 12 & 7 {
            4 => 64 << 10,
            5 => 256 << 10,
            6 => 1 << 20,
            _ => 4 << 20,
        }
    }

    fn block_cap(&self) -> usize {
        if self.legacy() {
            LEGACY_BOUND
        } else {
            self.block_size()
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum St {
    New,
    Read,
    Error,
}

// what Read does with the outcome of reading a block
enum Blk {
    EndOfStream,
    Err(CompErr),
}

impl From<CompErr> for Blk {
    fn from(error: CompErr) -> Blk {
        Blk::Err(error)
    }
}

/// lz4.NewReader(r) with the default (non concurrent) options.
pub(crate) struct Lz4Reader {
    src: Box<dyn Read + Send>,
    st: St,
    sticky: Option<CompErr>,
    frame: Frame,
    // the compressed block read last
    comp: Vec<u8>,
    comp_size: u32,
    comp_sum: u32,
    // the uncompressed block that is being handed out and the part of it already given
    data: Vec<u8>,
    idx: usize,
    cum: u32,
    dict: Vec<u8>,
    // an error that came with data: reported by the next read
    pending: Option<CompErr>,
}

impl Lz4Reader {
    pub fn new(source: impl Read + Send + 'static) -> Lz4Reader {
        let frame = Frame {
            magic: 0,
            flags: 0,
            content_size: 0,
            checksum: Xxh32::new(),
            size: 0,
        };
        Lz4Reader {
            src: Box::new(source),
            st: St::New,
            sticky: None,
            frame,
            comp: Vec::new(),
            comp_size: 0,
            comp_sum: 0,
            data: Vec::new(),
            idx: 0,
            cum: 0,
            dict: Vec::new(),
            pending: None,
        }
    }

    // io.ReadFull on the source
    fn read_full(&mut self, n: usize) -> Result<Vec<u8>, CompErr> {
        let mut buffer = vec![0u8; n];
        let mut got = 0;
        while got < n {
            match self.src.read(&mut buffer[got..]) {
                Ok(0) => return Err(if got == 0 { CompErr::Eof } else { CompErr::UnexpectedEof }),
                Ok(k) => got += k,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => {
                    return Err(CompErr::from_io(&error)
                        .cloned()
                        .unwrap_or_else(|| CompErr::Other(error.to_string())))
                }
            }
        }
        Ok(buffer)
    }

    fn read_u32(&mut self) -> Result<u32, CompErr> {
        Ok(word(&self.read_full(4)?))
    }

    // io.CopyN(io.Discard, src, n)
    fn discard(&mut self, mut n: u64) -> Result<(), CompErr> {
        while n > 0 {
            let k = n.min(8192) as usize;
            self.read_full(k)?;
            n -= k as u64;
        }
        Ok(())
    }

    // Frame.ParseHeaders
    fn parse_headers(&mut self) -> Result<(), CompErr> {
        loop {
            self.frame.magic = self.read_u32()?;
            let magic = self.frame.magic;
            if magic == MAGIC || magic == MAGIC_LEGACY {
                break;
            }
            if magic >> 8 != SKIP_MAGIC >> 8 {
                return Err(listed(ERR_BAD_MAGIC.to_string()));
            }
            let skip = self.read_u32().map_err(unexpected_eof)?;
            self.discard(skip as u64).map_err(unexpected_eof)?;
        }
        self.descriptor().map_err(unexpected_eof)?;
        self.frame.checksum = Xxh32::new();
        self.frame.size = 0;
        Ok(())
    }

    // FrameDescriptor.initR
    fn descriptor(&mut self) -> Result<(), CompErr> {
        if self.frame.legacy() {
            self.frame.flags = 0;
            return Ok(());
        }
        let mut buffer = self.read_full(3)?;
        let flags = u16::from_le_bytes([buffer[0], buffer[1]]);
        self.frame.flags = flags;
        let extra = if self.frame.has_size() { 8 } else { 0 } + if flags & 1 != 0 { 4 } else { 0 };
        if extra > 0 {
            buffer.extend(self.read_full(extra)?);
        }
        if self.frame.has_size() {
            self.frame.content_size = u64::from_le_bytes(buffer[2..10].try_into().expect("8 bytes"));
        }
        let stored = buffer[buffer.len() - 1];
        let body = &buffer[..buffer.len() - 1];
        let checksum = (checksum_zero(body) >> 8) as u8;
        if stored != checksum {
            return Err(listed(format!(
                "{ERR_HEADER_CHECKSUM}: got {checksum:x}; expected {stored:x}"
            )));
        }
        self.check_flags(body)
    }

    fn check_flags(&self, body: &[u8]) -> Result<(), CompErr> {
        let flags = self.frame.flags;
        if flags >> 6 & 3 != 1 {
            return Err(plain(format!("{}: version {}", ERR_DESCRIPTOR, flags >> 6 & 3)));
        }
        if flags & DESCRIPTOR_RESERVED != 0 {
            return Err(plain(format!(
                "{}: reserved bits {:#06x} set",
                ERR_DESCRIPTOR,
                flags & DESCRIPTOR_RESERVED
            )));
        }
        if flags & 1 != 0 {
            let id = word(&body[body.len() - 4..]);
            return Err(plain(format!("{ERR_DESCRIPTOR}: dictionary ID {id:#x}")));
        }
        if !(4..=7).contains(&(flags >> 12 & 7)) {
            return Err(plain(ERR_BLOCK_SIZE.to_string()));
        }
        Ok(())
    }

    // Reader.init: the headers and the buffers of the frame
    fn init(&mut self) -> Result<(), CompErr> {
        self.parse_headers()?;
        self.data = Vec::new();
        self.idx = 0;
        self.cum = 0;
        Ok(())
    }

    // the start of a legacy block: concatenated frames are skipped, a size equal to the data so far is the trailer of
    // the Linux kernel format unless one more byte follows (it then is the first byte of the block)
    fn legacy_start(&mut self, mut x: u32) -> Result<(u32, Option<u8>), Blk> {
        while x == MAGIC_LEGACY {
            x = self.read_u32()?;
        }
        if x != self.cum {
            return Ok((x, None));
        }
        match self.read_full(1) {
            Err(CompErr::Eof) => Err(Blk::EndOfStream),
            Err(error) => Err(Blk::Err(error)),
            Ok(buffer) => Ok((x, Some(buffer[0]))),
        }
    }

    // FrameDataBlock.Read: the next compressed block into `comp`
    fn read_comp(&mut self) -> Result<(), Blk> {
        let legacy = self.frame.legacy();
        let x = match self.read_u32() {
            Ok(x) => x,
            Err(error) if legacy => return Err(Blk::Err(error)),
            Err(error) => return Err(Blk::Err(unexpected_eof(error))),
        };
        let (x, first) = if legacy {
            self.legacy_start(x)?
        } else if x == 0 {
            return Err(Blk::EndOfStream);
        } else {
            (x, None)
        };
        self.comp_size = x;
        let size = (x & 0x7FFF_FFFF) as usize;
        let read = usize::from(first.is_some());
        if size > self.frame.block_cap() || size < read {
            return Err(Blk::Err(plain(ERR_BLOCK_SIZE.to_string())));
        }
        let rest = self.read_full(size - read).map_err(unexpected_eof)?;
        self.comp = first.into_iter().chain(rest).collect();
        if self.frame.block_checksum() {
            self.comp_sum = self.read_u32().map_err(unexpected_eof)?;
        }
        Ok(())
    }

    // FrameDataBlock.Uncompress into dst (whose length is the block size); the number of bytes
    fn uncompress(&mut self, destination: &mut [u8]) -> Result<usize, CompErr> {
        let n = if self.comp_size >> 31 & 1 != 0 {
            if self.comp.len() > destination.len() {
                return Err(listed(ERR_INVALID_SOURCE.to_string()));
            }
            destination[..self.comp.len()].copy_from_slice(&self.comp);
            self.comp.len()
        } else if self.comp.is_empty() {
            0
        } else {
            decode_block(&self.comp, destination, &self.dict).map_err(|_| listed(ERR_INVALID_SOURCE.to_string()))?
        };
        if self.frame.block_checksum() {
            let checksum = checksum_zero(&self.comp);
            if checksum != self.comp_sum {
                return Err(listed(format!(
                    "{}: got {:x}; expected {:x}",
                    ERR_BLOCK_CHECKSUM, checksum, self.comp_sum
                )));
            }
        }
        if self.frame.content_checksum() {
            self.frame.checksum.write(&destination[..n]);
        }
        self.frame.size += n as u64;
        Ok(n)
    }

    // Reader.read: the next block, into `buf` when it has room for a whole block, else into `data` (then 0 is returned)
    fn read_block(&mut self, buffer: &mut [u8]) -> Result<usize, Blk> {
        self.read_comp()?;
        let cap = self.frame.block_size();
        let (n, direct) = if buffer.len() >= cap {
            (self.uncompress(&mut buffer[..cap])?, true)
        } else {
            let mut out = std::mem::take(&mut self.data);
            out.clear();
            out.resize(cap, 0);
            let n = self.uncompress(&mut out)?;
            out.truncate(n);
            self.data = out;
            (n, false)
        };
        let decoded: &[u8] = if direct { &buffer[..n] } else { &self.data };
        if !self.frame.independent() {
            Lz4Reader::keep_dict(&mut self.dict, decoded);
        }
        self.cum = self.cum.wrapping_add(n as u32);
        if direct {
            self.data.clear();
            return Ok(n);
        }
        Ok(0)
    }

    fn keep_dict(dict: &mut Vec<u8>, destination: &[u8]) {
        if dict.len() + destination.len() > 128 * 1024 {
            let preserve = (64 * 1024usize).saturating_sub(destination.len());
            dict.drain(..dict.len() - preserve);
        }
        dict.extend_from_slice(destination);
    }

    // Frame.CloseR
    fn close_frame(&mut self) -> Result<(), CompErr> {
        if self.frame.legacy() {
            return Ok(());
        }
        if self.frame.content_checksum() {
            let want = self.read_u32().map_err(unexpected_eof)?;
            let checksum = self.frame.checksum.sum32();
            if checksum != want {
                return Err(listed(format!(
                    "{ERR_FRAME_CHECKSUM}: got {checksum:x}; expected {want:x}"
                )));
            }
        }
        if self.frame.has_size() && self.frame.size != self.frame.content_size {
            return Err(plain(format!(
                "{}: got {}; expected {}",
                ERR_CONTENT_SIZE, self.frame.size, self.frame.content_size
            )));
        }
        Ok(())
    }

    // Reader.Reset: the frame is done, the next one starts
    fn reset_frame(&mut self) {
        self.frame.magic = 0;
        self.frame.content_size = 0;
        self.st = St::New;
        self.sticky = None;
        self.data = Vec::new();
        self.idx = 0;
    }

    // _State.next / check: the sticky error of the reader
    fn fail(&mut self, error: &CompErr, tmpl: &str) {
        let text = tmpl.replace("{}", &error.to_string());
        self.sticky = Some(match error {
            CompErr::Eof => CompErr::Eof,
            CompErr::Listed(_) => CompErr::Listed(text),
            _ => CompErr::Other(text),
        });
        self.st = St::Error;
    }

    // after the end of a frame: its trailer and the next frame's header
    fn next_frame(&mut self) -> Result<(), CompErr> {
        self.close_frame().inspect_err(|error| {
            self.fail(error, "{}[readState]");
        })?;
        self.reset_frame();
        self.start()
    }

    // init + state transition
    fn start(&mut self) -> Result<(), CompErr> {
        match self.init() {
            Ok(()) => {
                self.st = St::Read;
                Ok(())
            }
            Err(error) => {
                self.fail(&error, "newState: {}");
                Err(error)
            }
        }
    }

    // one pass of Read's loop: data into buf[n..]; Err when the stream ends or breaks
    fn fill_once(&mut self, buffer: &mut [u8], n: usize) -> Result<usize, CompErr> {
        loop {
            match self.read_block(&mut buffer[n..]) {
                Ok(k) => return Ok(k),
                Err(Blk::EndOfStream) => self.next_frame()?,
                Err(Blk::Err(CompErr::Eof)) => {
                    let result = self.close_frame();
                    self.reset_frame();
                    let error = result.err().unwrap_or(CompErr::Eof);
                    self.fail(&error, "{}[readState]");
                    return Err(error);
                }
                Err(Blk::Err(error)) => {
                    self.fail(&error, "{}[readState]");
                    return Err(error);
                }
            }
        }
    }

    // the part of the current block that is left, as far as `dst` takes it
    fn take_buffered(&mut self, destination: &mut [u8]) -> usize {
        let bn = destination.len().min(self.data.len() - self.idx);
        destination[..bn].copy_from_slice(&self.data[self.idx..self.idx + bn]);
        self.idx = if self.idx + bn == self.data.len() {
            0
        } else {
            self.idx + bn
        };
        bn
    }

    // Reader.Read: (bytes, error); the buffer is filled across blocks
    fn read_go(&mut self, buffer: &mut [u8]) -> (usize, Option<CompErr>) {
        if self.st == St::Error {
            return (0, self.sticky.clone());
        }
        if self.st == St::New
            && let Err(error) = self.start() {
                return (0, Some(error));
            }
        let mut n = 0;
        while n < buffer.len() {
            let mut bn = 0;
            if self.idx == 0 {
                match self.fill_once(buffer, n) {
                    Ok(k) => bn = k,
                    Err(error) => return (n, Some(error)),
                }
            }
            if bn == 0 {
                bn = self.take_buffered(&mut buffer[n..]);
            }
            n += bn;
        }
        (n, None)
    }
}

impl Read for Lz4Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if let Some(error) = self.pending.take() {
            return if error == CompErr::Eof { Ok(0) } else { Err(error.into_io()) };
        }
        match self.read_go(buffer) {
            (0, Some(CompErr::Eof)) => Ok(0),
            (0, Some(error)) => Err(error.into_io()),
            (n, Some(error)) => {
                self.pending = Some(error);
                Ok(n)
            }
            (n, None) => Ok(n),
        }
    }
}
