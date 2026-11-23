use crate::internal::s3select::lz4frame::checksum_zero;
use crate::internal::s3select::{Bzip2Reader, Lz4Reader, ZstdReader, gzip_new_reader};
use std::io::{Cursor, Read, Write};

pub(in super::super) struct Lz4Options {
    pub(crate) independent: bool,
    pub(crate) block_checksum: bool,
    pub(crate) content_checksum: bool,
    pub(crate) content_size: bool,
}
