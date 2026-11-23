use crate::internal::s3select::lz4frame::checksum_zero;
use crate::internal::s3select::{Bzip2Reader, Lz4Reader, ZstdReader, gzip_new_reader};
use std::io::{Cursor, Read, Write};

pub(super) type Decode<'a> = &'a dyn Fn(Vec<u8>) -> std::io::Result<Vec<u8>>;
