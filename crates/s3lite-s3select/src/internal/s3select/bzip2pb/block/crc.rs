use crate::internal::s3select::bzip2pb::block::tree_read::crc_table;

/// crc: the bzip2 block CRC, kept in its finished form like the Go code.
#[derive(Default)]
pub(super) struct Crc {
    pub(super) val: u32,
}

impl Crc {
pub(super) fn update(&mut self, buffer: &[u8]) {
        let table = crc_table();
        let mut crc = !self.val;
        for &byte in buffer {
            crc = (crc << 8) ^ table[((crc >> 24) as u8 ^ byte) as usize];
        }
        self.val = !crc;
    }
}
