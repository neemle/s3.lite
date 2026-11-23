//! PORT OF go-src/cmd/xl-storage-meta-inline.go (403 lines)

#![warn(unused_must_use)]

mod xl_meta_inline_data;
mod constants;
mod xl_storage_meta_inline_functions;

pub use xl_meta_inline_data::XlMetaInlineData;
pub(crate) use constants::XL_META_INLINE_DATA_VER;

use xl_storage_meta_inline_functions::{collect_keys, inline_data_error, read_entry, remove_key_matcher};
