//! PORT OF go-src/internal/s3select/jstream/scratch.go (44 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

pub struct scratch {
    pub data: Vec<u8>,
    pub fill: usize,
}

impl scratch {
    /// reset scratch buffer
    pub fn reset(&mut self) {
        self.fill = 0;
    }

    /// bytes returns the written contents of scratch buffer
    pub fn bytes(&self) -> &[u8] {
        &self.data[0..self.fill]
    }

    /// grow scratch buffer
    pub fn grow(&mut self) {
        let mut ndata = vec![0u8; self.data.len() * 2];
        ndata[..self.data.len()].copy_from_slice(&self.data);
        self.data = ndata;
    }

    /// append single byte to scratch buffer
    pub fn add(&mut self, c: u8) {
        if self.fill + 1 >= self.data.len() {
            self.grow();
        }

        self.data[self.fill] = c;
        self.fill += 1;
    }

    /// append encoded rune to scratch buffer
    pub fn addRune(&mut self, r: i32) -> usize {
        if self.fill + 4 >= self.data.len() {
            // utf8.UTFMax
            self.grow();
        }

        // utf8.EncodeRune: invalid runes (surrogates, out of range) are encoded as U+FFFD
        let ch = u32::try_from(r).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}');
        let n = ch.encode_utf8(&mut self.data[self.fill..]).len();
        self.fill += n;
        n
    }
}
