//! github.com/cosnicolaou/pbzip2/internal/bitstream: bit aligned search for the bzip2 block magic (with the exact
//! lookup tables of the Go code, collisions included), the trailer search and the bit writer used to merge blocks.
//! DOS-83.
use std::collections::HashMap;
use std::sync::OnceLock;

pub(crate) const FILE_MAGIC: [u8; 2] = [0x42, 0x5a];
pub(crate) const BLOCK_MAGIC: [u8; 6] = [0x31, 0x41, 0x59, 0x26, 0x53, 0x59];
pub(crate) const EOS_MAGIC: [u8; 6] = [0x17, 0x72, 0x45, 0x38, 0x50, 0x90];

/// ShiftRight: the whole slice one bit to the right, the carry runs from each byte into the next.
pub(crate) fn shift_right(input: &mut [u8]) {
    for pos in (1..input.len()).rev() {
        input[pos] = (input[pos] >> 1) & 0x7f | (input[pos - 1] & 1) << 7;
    }
    if !input.is_empty() {
        input[0] >>= 1;
    }
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

pub struct Tables {
    pretest: [bool; 256],
    first: HashMap<u32, u8>,
    second: HashMap<u32, u8>,
}

fn second_word_map(magic: &[u8; 6]) -> HashMap<u32, u8> {
    let mut second = HashMap::with_capacity(256 * 256 * 8);
    for i in 0..256usize {
        for j in 0..256usize {
            let mut word = [0, magic[3], magic[4], magic[5], i as u8, j as u8];
            second.insert(le32(&word[2..]), 0u8);
            for shift in 1..8u8 {
                shift_right(&mut word);
                second.insert(le32(&word[2..]), shift);
            }
        }
    }
    second
}

fn first_word_map(magic: &[u8; 6]) -> HashMap<u32, u8> {
    let mut first = HashMap::with_capacity(257);
    let mut word = [magic[0], magic[1], magic[2], magic[3], 0, 0];
    first.insert(le32(&word[..4]), 0u8);
    let (mut to, mut mask) = (2u32, 0xffu8);
    for shift in 1..=7u8 {
        shift_right(&mut word);
        mask >>= 1;
        for j in 0..to {
            word[0] = (word[0] & mask) | ((j as u8) << (8 - shift));
            first.insert(le32(&word[..4]), shift);
        }
        to <<= 1;
    }
    first
}

/// Init: the three tables for the block magic (built once).
pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut t2 = [BLOCK_MAGIC[0], BLOCK_MAGIC[1], BLOCK_MAGIC[2]];
        let mut pretest = [false; 256];
        for _ in 0..8 {
            pretest[t2[1] as usize] = true;
            shift_right(&mut t2);
        }
        Tables {
            pretest,
            first: first_word_map(&BLOCK_MAGIC),
            second: second_word_map(&BLOCK_MAGIC),
        }
    })
}

// the 4 bytes after the first word; the end of the input is padded with zeros
fn next_word(input: &[u8], pos: usize) -> u32 {
    let mut temporary = [0u8; 4];
    match input.len() - pos {
        0 | 1 => {}
        n => temporary[..n.min(4)].copy_from_slice(&input[pos..pos + n.min(4)]),
    }
    le32(&temporary)
}

/// Scan: (byte offset, bit offset) of the first occurrence of the block magic, (-1, -1) if there is none.
pub fn scan(input: &[u8]) -> (i64, i64) {
    let tables = tables();
    let (mut pos, il) = (1usize, input.len());
    while pos + 4 <= il {
        if !tables.pretest[input[pos] as usize] {
            pos += 1;
            continue;
        }
        pos -= 1;
        let Some(&shift) = tables.first.get(&le32(&input[pos..pos + 4])) else {
            pos += 2;
            continue;
        };
        let rpos = pos + 1;
        pos += 4;
        let nv = next_word(input, pos);
        match tables.second.get(&nv) {
            Some(&second_shift) if second_shift == shift => return (rpos as i64 - 1, shift as i64),
            _ => pos = rpos + 1,
        }
    }
    (-1, -1)
}

/// FindTrailingMagicAndCRC: (crc, length, offset in bits); length -1 when there is no trailer.
pub(crate) fn find_trailing_magic_and_crc(buffer: &[u8], trailer: &[u8]) -> (Vec<u8>, i64, i64) {
    let length = buffer.len();
    if length < 10 {
        return (Vec::new(), -1, -1);
    }
    let aligned = &buffer[length - 10..];
    if aligned.starts_with(trailer) {
        return (aligned[6..10].to_vec(), 10, 0);
    }
    if length < 11 {
        return (Vec::new(), -1, -1);
    }
    let mut unaligned = buffer[length - 11..].to_vec();
    for offset in 0..7 {
        shift_right(&mut unaligned);
        if unaligned[1..].starts_with(trailer) {
            return (unaligned[7..11].to_vec(), 10, 7 - offset);
        }
    }
    (Vec::new(), -1, -1)
}

// copyAndShiftRight: a copy with one spare byte, shifted n bits to the right
fn copy_and_shift_right(n: usize, data: &[u8]) -> Vec<u8> {
    let mut padded = data.to_vec();
    padded.push(0);
    for _ in 0..n {
        shift_right(&mut padded);
    }
    padded
}

/// BitWriter
pub(crate) struct BitWriter {
    buf: Vec<u8>,
    len_in_bits: usize,
}

impl BitWriter {
    pub fn new(data: &[u8], len_bits: usize) -> BitWriter {
        BitWriter {
            buf: data.to_vec(),
            len_in_bits: len_bits,
        }
    }

    /// Append: `len_bits` bits of `data`, starting at bit `offset_bits` of its first byte.
    pub fn append(&mut self, data: &[u8], offset_bits: usize, len_bits: usize) {
        let trailing = self.len_in_bits % 8;
        if trailing == 0 {
            if offset_bits > 0 {
                self.buf
                    .extend_from_slice(&copy_and_shift_right(8 - offset_bits, data)[1..]);
            } else {
                self.buf.extend_from_slice(data);
            }
            self.len_in_bits += len_bits;
            return;
        }
        let shifted;
        let data = if trailing > offset_bits {
            shifted = copy_and_shift_right(trailing - offset_bits, data);
            &shifted[..]
        } else if trailing < offset_bits {
            shifted = copy_and_shift_right(8 - offset_bits + trailing, data)[1..].to_vec();
            &shifted[..]
        } else {
            data
        };
        let (trailing_mask, leading_mask) = (0xffu8 << (8 - trailing), 0xffu8 >> trailing);
        let last = self.buf.len() - 1;
        self.buf[last] = (self.buf[last] & trailing_mask) | (data[0] & leading_mask);
        self.buf.extend_from_slice(&data[1..]);
        self.len_in_bits += len_bits;
    }

    pub fn data(self) -> (Vec<u8>, usize) {
        (self.buf, self.len_in_bits)
    }
}
