// the entropy decoded block before the inverse BWT
pub(super) struct Block {
    pub(super) tt: Vec<u32>,
    pub(super) counts: [usize; 256],
    pub(super) orig_ptr: usize,
    pub(super) want_crc: u32,
}
