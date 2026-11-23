use std::io::{BufRead, BufReader, Read};
use crate::internal::s3select::flate::constants::{CHUNK_BITS, COUNT_MASK, NUM_CHUNKS, VALUE_SHIFT};

/// huffmanDecoder: the table is kept between blocks like Go keeps it.
pub(super) struct Huff {
    pub(super) max_read: u32,
    pub(super) chunks: Box<[u16; NUM_CHUNKS]>,
    pub(super) links: Vec<Vec<u16>>,
    pub(super) link_mask: u32,
}

impl Huff {
pub(super) fn new() -> Huff {
        Huff {
            max_read: 0,
            chunks: Box::new([0u16; NUM_CHUNKS]),
            links: Vec::new(),
            link_mask: 0,
        }
    }

pub(super) fn lookup(&self, bits: u32) -> (u16, u32) {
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
    pub(super) fn count(lengths: &[i32]) -> ([i32; 16], usize, usize) {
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
    pub(super) fn init(&mut self, lengths: &[i32]) -> bool {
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
