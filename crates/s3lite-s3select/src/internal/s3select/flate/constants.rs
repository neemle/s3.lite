use std::io::{BufRead, BufReader, Read};

pub(super) const MAX_NUM_LIT: usize = 286;

pub(super) const MAX_NUM_DIST: u32 = 30;

pub(super) const NUM_CODES: usize = 19;

pub(super) const CHUNK_BITS: u32 = 9;

pub(super) const NUM_CHUNKS: usize = 1 << CHUNK_BITS;

pub(super) const COUNT_MASK: u16 = 15;

pub(super) const VALUE_SHIFT: u32 = 4;

pub(super) const HIST_SIZE: usize = 32768;

pub(super) const CODE_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

// (length - 3, extra bits) of the length codes 257..=285
pub(super) const DEC_CODE_TO_LEN: [(u8, u8); 29] = [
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
