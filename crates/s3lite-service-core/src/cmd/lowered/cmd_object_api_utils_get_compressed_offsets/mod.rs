//! Items lowered out of `cmd/object_api_utils/part_03_get_compressed_offsets` so that the crates form a DAG (services split, phase A).

mod compressed_start;
mod object_reader;
mod cleanups;
mod obj_reader_fn;
mod sync_io_reader;
mod object_read_request;
mod decrypt_start;
mod compressed_read;
mod encrypted_read;
#[cfg(test)]
mod legacy_start;
#[cfg(test)]
mod start_differential_tests;
#[cfg(test)]
mod read_gap_tests;
#[cfg(test)]
mod compressed_object_tests;
#[cfg(test)]
mod indexed_compressed_read_tests;
#[cfg(test)]
mod object_reader_precondition_tests;

pub use compressed_start::CompressedStart;
pub use object_reader::{
    block_on_sync, locate_in_index, new_get_object_reader, new_get_object_reader_from_reader,
    plain_reader_fn, run_cleanups, stored_form, sync_read_from,
};
pub use cleanups::Cleanups;
pub use obj_reader_fn::ObjReaderFn;
pub use sync_io_reader::SyncIoReader;
pub use object_read_request::ObjectReadRequest;
pub use decrypt_start::DecryptStart;
pub use compressed_read::CompressedRead;
pub use encrypted_read::EncryptedRead;
pub use s3lite_types::reloc::readers::GetObjectReader;
pub use s3lite_types::reloc::readers::new_put_obj_reader;
pub use s3lite_types::reloc::readers::PutObjReader;
pub use s3lite_types::reloc::readers::SealMD5CurrFn;
pub use s3lite_types::reloc::readers::seal_e_tag;
pub use s3lite_types::reloc::readers::seal_e_tag_fn;
