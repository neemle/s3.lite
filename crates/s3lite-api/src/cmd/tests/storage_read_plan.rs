//! The buffer a whole-file read of a drive reserves: only for a range that exists in the file and is under the ceiling.
use super::server::TestServer;
use anyhow::anyhow;
use crate::cmd::storage_rest_read_plan::{
    ReadRange, configured_max_read_file_length, max_read_file_length, plan_read_file,
    reserve_read_file_buffer,
};
use crate::cmd::storage_rest_server::MAX_READ_FILE_LENGTH;
use crate::cmd::storage_rest_server_guard::GuardedStorage;
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::Result;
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
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

fn refused_as(result: Result<Vec<u8>>, expected: &dyn std::fmt::Display) -> bool {
    matches!(result, Err(error) if error.to_string() == expected.to_string())
}

fn eof_kind(error: &anyhow::Error) -> Option<std::io::ErrorKind> {
    error.downcast_ref::<std::io::Error>().map(std::io::Error::kind)
}

#[test]
fn a_read_is_planned_only_for_a_range_inside_the_file_and_under_the_ceiling() {
    let invalid = RequestError::InvalidArgument;
    for (offset, length) in [(-1, 1), (0, -1), (0, 101)] {
        assert!(refused_as(plan_read_file(offset, length, 1000, 100).map(|size| vec![0; size]), &invalid), "{offset} {length}");
    }
    assert_eq!(plan_read_file(5, 10, 15, 100).unwrap(), 10, "the range ends where the file does");
    let past_the_end = plan_read_file(6, 10, 15, 100).expect_err("the range leaves the file");
    assert_eq!(eof_kind(&past_the_end), Some(std::io::ErrorKind::UnexpectedEof));
    let overflow = plan_read_file(i64::MAX, 1, i64::MAX, 100).expect_err("an offset at the end of the numbers");
    assert_eq!(eof_kind(&overflow), Some(std::io::ErrorKind::UnexpectedEof));
}

#[test]
fn the_ceiling_is_the_number_of_the_environment_when_it_is_positive_and_the_largest_part_otherwise() {
    assert_eq!(max_read_file_length(Some(" 4096 ")), 4096);
    for unusable in [None, Some(""), Some("many"), Some("0"), Some("-5")] {
        assert_eq!(max_read_file_length(unusable), MAX_READ_FILE_LENGTH, "{unusable:?}");
    }
    assert_eq!(configured_max_read_file_length(), MAX_READ_FILE_LENGTH, "the tests run without the variable");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buffer_of_a_read_is_reserved_after_the_file_was_looked_at() {
    let server = TestServer::start("read-plan").await;
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
    let storage = GuardedStorage { storage_api: drive, meta: MetaPrefix::default() };
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "planvol".to_string()).await.unwrap();
    storage.write_all(&ctx, "planvol".to_string(), "dir/file.txt".to_string(), b"0123456789".to_vec()).await.unwrap();
    let range = |path: &str, offset: i64, length: i64| ReadRange { volume: "planvol".to_string(), path: path.to_string(), offset, length };

    assert_eq!(reserve_read_file_buffer(&storage, &ctx, &range("dir/file.txt", 2, 5)).await.unwrap(), vec![0u8; 5]);
    assert!(reserve_read_file_buffer(&storage, &ctx, &range("dir/file.txt", 5, 0)).await.unwrap().is_empty(), "nothing to read, nothing to reserve");
    let invalid = RequestError::InvalidArgument;
    for (offset, length) in [(-1, 1), (0, -1), (0, 6 << 30)] {
        assert!(refused_as(reserve_read_file_buffer(&storage, &ctx, &range("dir/file.txt", offset, length)).await, &invalid), "{offset} {length}");
    }
    let past_the_end = reserve_read_file_buffer(&storage, &ctx, &range("dir/file.txt", 5, 6)).await.expect_err("past the end of the file");
    assert_eq!(eof_kind(&past_the_end), Some(std::io::ErrorKind::UnexpectedEof));
    assert!(refused_as(reserve_read_file_buffer(&storage, &ctx, &range("dir/nothing", 0, 1)).await, &StorageError::FileNotFound), "the answer of the read itself for a file that is not there");
    assert!(reserve_read_file_buffer(&storage, &ctx, &range("dir", 0, 1)).await.is_err(), "a directory is no file");
}
