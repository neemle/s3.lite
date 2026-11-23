use std::io::{BufRead, BufReader, Read};
use crate::internal::s3select::flate::br::Br;
use crate::internal::s3select::flate::f_err::FErr;
use crate::internal::s3select::flate::eof_read::{fixed_decoder, no_eof, read_byte, read_full};
use crate::internal::s3select::flate::constants::{CODE_ORDER, MAX_NUM_DIST, MAX_NUM_LIT, NUM_CODES, VALUE_SHIFT};
use crate::internal::s3select::flate::huff::Huff;
use crate::internal::s3select::flate::dict::Dict;
use crate::internal::s3select::flate::step::Step;
use crate::internal::s3select::flate::which::Which;

/// The decompressor (Go: flate.decompressor, default flush mode).
pub(crate) struct Inflate {
    pub(super) roffset: i64,
    pub(super) h1: Huff,
    pub(super) h2: Huff,
    pub(super) fixed: Huff,
    pub(super) bits: [i32; MAX_NUM_LIT + MAX_NUM_DIST as usize],
    pub(super) codebits: [i32; NUM_CODES],
    pub(super) dict: Dict,
    pub(super) step: Step,
    pub(super) step_dict: bool,
    pub(super) err: Option<FErr>,
    pub(super) to_read: Vec<u8>,
    pub(super) to_read_pos: usize,
    pub(super) use_fixed: bool,
    pub(super) copy_len: usize,
    pub(super) copy_dist: usize,
    pub(super) bit_buffer: u32,
    pub(super) nb: u32,
    pub(super) final_: bool,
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
    pub(super) fn copy_out(&mut self, out: &mut [u8]) -> (usize, Option<FErr>) {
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

pub(super) fn set_to_read(&mut self, data: Vec<u8>) {
        self.to_read = data;
        self.to_read_pos = 0;
    }

pub(super) fn do_step(&mut self, reader: &mut Br) {
        match self.step {
            Step::CopyData => self.copy_data(reader),
            Step::NextBlock => self.next_block(reader),
            Step::Huffman => self.huffman_block(reader),
        }
    }

pub(super) fn more_bits(&mut self, reader: &mut Br) -> Result<(), FErr> {
        let byte = read_byte(reader).map_err(no_eof)?;
        self.roffset += 1;
        self.bit_buffer |= (byte as u32) << (self.nb & 31);
        self.nb += 8;
        Ok(())
    }

pub(super) fn need_bits(&mut self, reader: &mut Br, n: u32) -> Result<(), FErr> {
        while self.nb < n {
            self.more_bits(reader)?;
        }
        Ok(())
    }

pub(super) fn next_block(&mut self, reader: &mut Br) {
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
    pub(super) fn read_huffman(&mut self, reader: &mut Br) -> Result<(), FErr> {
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
    pub(super) fn read_counts(&mut self, reader: &mut Br) -> Result<(usize, usize, usize), FErr> {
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
    pub(super) fn take_bits(&mut self, reader: &mut Br, n: u32) -> Result<u32, FErr> {
        self.need_bits(reader, n)?;
        let bits = self.bit_buffer & ((1u32 << n) - 1);
        self.bit_buffer >>= n;
        self.nb -= n;
        Ok(bits)
    }

// HLIT + 257 and HDIST + 1 code lengths with the code length code
    pub(super) fn read_lengths(&mut self, reader: &mut Br, nlit: usize, ndist: usize) -> Result<(), FErr> {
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
                // (the code length code has 19 symbols: this is 18)
                _ => (11, 7, 0),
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
    pub(super) fn huff_sym(&mut self, reader: &mut Br, which: Which) -> Result<usize, FErr> {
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
    pub(super) fn take_symbol(&mut self, chunk: u16, n: u32) -> Result<usize, FErr> {
        if n == 0 {
            return Err(FErr::Corrupt(self.roffset));
        }
        self.bit_buffer >>= n;
        self.nb -= n;
        Ok((chunk >> VALUE_SHIFT) as usize)
    }

pub(super) fn decoder(&self, w: Which) -> &Huff {
        match w {
            Which::Fixed => &self.fixed,
            Which::Lit => &self.h1,
            Which::Dist => &self.h2,
        }
    }
}
