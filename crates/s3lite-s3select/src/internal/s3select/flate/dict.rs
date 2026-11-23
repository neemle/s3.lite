use std::io::{BufRead, BufReader, Read};
use crate::internal::s3select::flate::constants::HIST_SIZE;

/// dictDecoder: the 32 KiB sliding window.
pub(super) struct Dict {
    pub(super) hist: Vec<u8>,
    pub(super) wr_pos: usize,
    pub(super) rd_pos: usize,
    pub(super) full: bool,
}

impl Dict {
pub(super) fn new() -> Dict {
        Dict {
            hist: vec![0u8; HIST_SIZE],
            wr_pos: 0,
            rd_pos: 0,
            full: false,
        }
    }

pub(super) fn hist_size(&self) -> usize {
        if self.full {
            self.hist.len()
        } else {
            self.wr_pos
        }
    }

pub(super) fn avail_read(&self) -> usize {
        self.wr_pos - self.rd_pos
    }

pub(super) fn avail_write(&self) -> usize {
        self.hist.len() - self.wr_pos
    }

pub(super) fn write_byte(&mut self, byte: u8) {
        self.hist[self.wr_pos] = byte;
        self.wr_pos += 1;
    }

// the bytes ready to be emitted
    pub(super) fn read_flush(&mut self) -> Vec<u8> {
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
    pub(super) fn try_write_copy(&mut self, dist: usize, length: usize) -> usize {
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
    pub(super) fn write_copy(&mut self, dist: usize, length: usize) -> usize {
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
