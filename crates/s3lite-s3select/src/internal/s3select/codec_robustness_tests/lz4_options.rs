
pub(in super::super) struct Lz4Options {
    pub(crate) independent: bool,
    pub(crate) block_checksum: bool,
    pub(crate) content_checksum: bool,
    pub(crate) content_size: bool,
}
