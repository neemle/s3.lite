use crate::internal::s3select::bzip2pb::block::tree::Tree;

// the Huffman / MTF / run length loop of readBlock
pub(super) struct Entropy<'a> {
    pub(super) trees: &'a [Tree],
    pub(super) selectors: &'a [u8],
    pub(super) num_symbols: usize,
    pub(super) block_size: usize,
}
