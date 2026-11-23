//! PORT OF go-src/internal/etag/etag.go (424 lines)

#![warn(unused_must_use)]

mod e_tag;
mod constants;
mod content_dare;

pub use e_tag::ETag;
pub use content_dare::{
    content_md5_requested, decrypt, equal, from_content_md5, get_value, multipart, parse,
    parse_text, set,
};

use constants::{CONTENT_MD5, DARE_HEADER_SIZE, DARE_TAG_SIZE};
