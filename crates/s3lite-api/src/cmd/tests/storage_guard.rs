//! The path rules of the storage REST server: what an internode payload may name before it reaches a drive.
use crate::cmd::storage_rest_server_guard::{
    guard_erasure_params, guard_object_paths, guard_paths, guard_versions, is_volume_root_alias,
};
use s3lite_types::cmd::{DeleteOptions, FileInfo, FileInfoVersions, ObjectPartInfo};
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_service_core::prelude::Result;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

fn denied(result: Result<()>) -> bool {
    result.err().is_some_and(|error| s3lite_errkit::has(&error, &StorageError::FileAccessDenied))
}

fn corrupt(result: Result<()>) -> bool {
    result.err().is_some_and(|error| s3lite_errkit::has(&error, &StorageError::FileCorrupt))
}

fn file_info(block_size: i64, data_blocks: usize, part_sizes: &[i64]) -> FileInfo {
    let mut info = FileInfo::default();
    info.erasure.block_size = block_size;
    info.erasure.data_blocks = data_blocks;
    info.parts = part_sizes.iter().map(|size| ObjectPartInfo { size: *size, ..Default::default() }).collect();
    info
}

#[test]
fn only_slashes_name_the_volume_root() {
    for alias in ["", "/", "///"] {
        assert!(is_volume_root_alias(alias), "{alias:?}");
    }
    for real in ["a", "/a", " ", ".", "\\"] {
        assert!(!is_volume_root_alias(real), "{real:?}");
    }
}

#[test]
fn traversal_is_refused_and_the_empty_path_is_not() {
    assert!(guard_paths(&["", "a/b", "a b/c"]).is_ok());
    for bad in ["..", "a/../b", "./a", "a/.", "..\\x"] {
        assert!(denied(guard_paths(&["fine", bad])), "{bad:?}");
    }
}

#[test]
fn destructive_calls_also_refuse_the_volume_root() {
    assert!(guard_object_paths(&["a/b", "c"]).is_ok());
    assert!(denied(guard_object_paths(&["a", ""])));
    assert!(denied(guard_object_paths(&["/"])));
    assert!(denied(guard_object_paths(&["a/../b"])));
}

#[test]
fn a_part_without_usable_erasure_parameters_is_corrupt() {
    assert!(guard_erasure_params(&file_info(1 << 20, 2, &[10, 0])).is_ok());
    assert!(corrupt(guard_erasure_params(&file_info(0, 2, &[10]))), "no block size");
    assert!(corrupt(guard_erasure_params(&file_info(1 << 20, 0, &[10]))), "no data blocks");
    assert!(guard_erasure_params(&file_info(0, 0, &[0])).is_ok(), "parts of zero length say nothing");
    assert!(corrupt(guard_erasure_params(&file_info(1 << 20, 2, &[10, -1]))), "negative size");
}

#[test]
fn a_batch_of_versions_is_refused_whole_for_one_bad_path() {
    let version = |data_dir: &str| FileInfo { data_dir: data_dir.to_string(), ..Default::default() };
    let object = |name: &str, versions: Vec<FileInfo>| FileInfoVersions { name: name.to_string(), versions, ..Default::default() };
    let options = DeleteOptions::default();
    assert!(guard_versions(&[object("a", vec![version(""), version("dir")])], &options).is_ok());
    assert!(denied(guard_versions(&[object("a", vec![]), object("../b", vec![])], &options)), "object name");
    assert!(denied(guard_versions(&[object("a", vec![version("dir"), version("../x")])], &options)), "data dir");
    assert!(denied(guard_versions(&[], &DeleteOptions { old_data_dir: "..".to_string(), ..Default::default() })), "old data dir");
}
