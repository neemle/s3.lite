use std::io::{BufRead, BufReader, Read};
use crate::internal::s3select::flate::br::Br;
use crate::internal::s3select::flate::f_err::FErr;
use crate::internal::s3select::flate::eof_read::{no_eof, read_full};
use crate::internal::s3select::flate::constants::{DEC_CODE_TO_LEN, MAX_NUM_DIST, MAX_NUM_LIT};
use crate::internal::s3select::flate::step::Step;
use crate::internal::s3select::flate::which::Which;
use crate::internal::s3select::flate::inflate::Inflate;

impl Inflate {
// a stored block
    pub(super) fn data_block(&mut self, reader: &mut Br) {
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
    pub(super) fn copy_data(&mut self, reader: &mut Br) {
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
        // (what is left to copy is more than what fits: the window is full)
        if self.dict.avail_write() == 0 {
            let flushed = self.dict.read_flush();
            self.set_to_read(flushed);
            self.step = Step::CopyData;
            return;
        }
        self.finish_block();
    }

pub(super) fn finish_block(&mut self) {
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
    pub(super) fn huffman_block(&mut self, reader: &mut Br) {
        self.step = Step::Huffman;
        if self.step_dict {
            // the window was flushed: what is left of the match (at most 258 bytes) fits into it
            self.copy_history();
        }
        while self.next_symbol(reader) {}
    }

// one more literal or match; false when the step has to return (a flush, the end of the block, an error)
    pub(super) fn next_symbol(&mut self, reader: &mut Br) -> bool {
        match self.read_symbol(reader) {
            Ok(more) => more,
            Err(error) => {
                self.err = Some(error);
                false
            }
        }
    }

// one literal or match; Ok(true) goes on, Ok(false) means the step has to return (flush or end of block)
    pub(super) fn read_symbol(&mut self, reader: &mut Br) -> Result<bool, FErr> {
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
    pub(super) fn copy_history(&mut self) -> bool {
        let mut count = self.dict.try_write_copy(self.copy_dist, self.copy_len);
        if count == 0 {
            count = self.dict.write_copy(self.copy_dist, self.copy_len);
        }
        self.copy_len -= count;
        // (what is left to copy is more than what fits: the window is full)
        if self.dict.avail_write() == 0 {
            let flushed = self.dict.read_flush();
            self.set_to_read(flushed);
            self.step_dict = true;
            return false;
        }
        true
    }

// the match length of the symbol v (> 256)
    pub(super) fn read_length(&mut self, reader: &mut Br, symbol: usize) -> Result<usize, FErr> {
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
    pub(super) fn read_dist(&mut self, reader: &mut Br) -> Result<u32, FErr> {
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
