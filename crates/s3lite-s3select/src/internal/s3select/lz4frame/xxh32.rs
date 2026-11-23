use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::lz4frame::constants::{P1, P2, P5};
use crate::internal::s3select::lz4frame::listed_plain::{avalanche, mix_tail, round, word};

/// XXH32 with seed 0 (internal/xxh32).
#[derive(Clone)]
pub(crate) struct Xxh32 {
    pub(super) state: [u32; 4],
    pub(super) total: u64,
    pub(super) buf: [u8; 16],
    pub(super) used: usize,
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
