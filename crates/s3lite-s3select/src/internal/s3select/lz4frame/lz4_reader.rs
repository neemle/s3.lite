use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::lz4frame::constants::{DESCRIPTOR_RESERVED, ERR_BAD_MAGIC, ERR_BLOCK_CHECKSUM, ERR_BLOCK_SIZE, ERR_DESCRIPTOR, ERR_HEADER_CHECKSUM, ERR_INVALID_SOURCE, MAGIC, MAGIC_LEGACY, SKIP_MAGIC};
use crate::internal::s3select::lz4frame::listed_plain::{checksum_zero, decode_block, listed, plain, unexpected_eof, word};
use crate::internal::s3select::lz4frame::xxh32::Xxh32;
use crate::internal::s3select::lz4frame::frame::Frame;
use crate::internal::s3select::lz4frame::st::St;
use crate::internal::s3select::lz4frame::blk::Blk;

/// lz4.NewReader(r) with the default (non concurrent) options.
pub(crate) struct Lz4Reader {
    pub(super) src: Box<dyn Read + Send>,
    pub(super) st: St,
    pub(super) sticky: Option<CompErr>,
    pub(super) frame: Frame,
    // the compressed block read last
    pub(super) comp: Vec<u8>,
    pub(super) comp_size: u32,
    pub(super) comp_sum: u32,
    // the uncompressed block that is being handed out and the part of it already given
    pub(super) data: Vec<u8>,
    pub(super) idx: usize,
    pub(super) cum: u32,
    pub(super) dict: Vec<u8>,
    // an error that came with data: reported by the next read
    pub(super) pending: Option<CompErr>,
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
    pub(super) fn read_full(&mut self, n: usize) -> Result<Vec<u8>, CompErr> {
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

pub(super) fn read_u32(&mut self) -> Result<u32, CompErr> {
        Ok(word(&self.read_full(4)?))
    }

// io.CopyN(io.Discard, src, n)
    pub(super) fn discard(&mut self, mut n: u64) -> Result<(), CompErr> {
        while n > 0 {
            let k = n.min(8192) as usize;
            self.read_full(k)?;
            n -= k as u64;
        }
        Ok(())
    }

// Frame.ParseHeaders
    pub(super) fn parse_headers(&mut self) -> Result<(), CompErr> {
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
    pub(super) fn descriptor(&mut self) -> Result<(), CompErr> {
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

pub(super) fn check_flags(&self, body: &[u8]) -> Result<(), CompErr> {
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
    pub(super) fn init(&mut self) -> Result<(), CompErr> {
        self.parse_headers()?;
        self.data = Vec::new();
        self.idx = 0;
        self.cum = 0;
        Ok(())
    }

// the start of a legacy block: concatenated frames are skipped, a size equal to the data so far is the trailer of
    // the Linux kernel format unless one more byte follows (it then is the first byte of the block)
    pub(super) fn legacy_start(&mut self, mut x: u32) -> Result<(u32, Option<u8>), Blk> {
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
    pub(super) fn read_comp(&mut self) -> Result<(), Blk> {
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
    pub(super) fn uncompress(&mut self, destination: &mut [u8]) -> Result<usize, CompErr> {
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
    pub(super) fn read_block(&mut self, buffer: &mut [u8]) -> Result<usize, Blk> {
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

pub(super) fn keep_dict(dict: &mut Vec<u8>, destination: &[u8]) {
        if dict.len() + destination.len() > 128 * 1024 {
            let preserve = (64 * 1024usize).saturating_sub(destination.len());
            dict.drain(..dict.len() - preserve);
        }
        dict.extend_from_slice(destination);
    }
}
