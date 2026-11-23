//! PORT OF go-src/cmd/erasure-metadata.go (712 lines)

#![warn(unused_must_use)]

mod constants;
mod object_quorum;
mod obj_props;
mod meta_target;
mod meta_writer;

pub use constants::S3LITE_ERASURE_UPGRADED;
pub use object_quorum::{
    common_parity, list_object_parities, object_part_index, object_part_index_nums,
    object_quorum_from_meta, pick_valid_file_info, write_all_metadata, write_unique_file_info,
};
pub(crate) use object_quorum::find_file_info_in_quorum;
pub use meta_target::MetaTarget;

use obj_props::{ObjProps};
use meta_writer::{MetaWriter};
