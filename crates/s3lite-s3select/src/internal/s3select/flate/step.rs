use std::io::{BufRead, BufReader, Read};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    CopyData,
    NextBlock,
    Huffman,
}
