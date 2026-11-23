use s3lite_service_core::cmd::{
    AppState, SyncIoReader, check_object_name_for_length_and_slash, get_complete_multipart_md5,
    get_disk_infos, has_prefix, has_space_for, is_string_equal, is_valid_bucket_name,
    is_valid_bucket_or_sys_name, new_get_object_reader_from_reader, part_number_to_range_spec,
};
use std::sync::Arc;
use s3lite_types::cmd::{CompletePart, DiskInfo, ObjectInfo, ObjectNamePrefixAsSlash, ObjectNameTooLong, ObjectPartInfo};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::{
    SyncGetObjectReader, check_roundtrip, compress_self_test, compression_index_encrypter,
    exclude_for_compression, get_hosts_slice, has_pattern, has_string_suffix_in_slice,
    is_compressible, new_s2_compress_reader, new_s2_compress_stream,
};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_kernel::domain::kernel::pathjoin::{get_key_separator, paths_join_prefix};
use s3lite_types::domain::types::get_md5_hash;
use s3lite_kernel::domain::kernel::bucketname::{
    is_reserved_or_invalid_bucket, is_sys_meta_bucket, is_sys_reserved_bucket,
};
use s3lite_service_core::internal::config::{compress, dns};
use s3lite_crypto::internal::crypto;
use crate::object_api_utils::tests::an_object::{cleanup_log, compression, headers};

#[tokio::test]
async fn a_reader_over_a_stream_runs_no_cleanup_until_it_is_closed() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let source: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(std::io::Cursor::new(b"payload".to_vec()));
    let cleanups = vec![cleanup_log(&log, "first"), cleanup_log(&log, "second")];
    let mut reader = new_get_object_reader_from_reader(source, ObjectInfo::default(), &ObjectOptions::default(), cleanups).await.expect("reader");
    assert!(log.lock().is_empty());
    reader.close().expect("close");
    assert_eq!(*log.lock(), vec!["second", "first"], "the last registered runs first");
}

#[tokio::test]
async fn a_failed_precondition_runs_the_cleanups_and_refuses_the_reader() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let options = ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { true }))), ..Default::default() };
    let source: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(std::io::Cursor::new(Vec::new()));
    let result = new_get_object_reader_from_reader(source, ObjectInfo::default(), &options, vec![cleanup_log(&log, "first"), cleanup_log(&log, "second")]).await;
    let error = result.err().expect("refused");
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::PreConditionFailed>(&error).is_some());
    assert_eq!(*log.lock(), vec!["second", "first"]);
    let passing = ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() };
    let source: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(std::io::Cursor::new(Vec::new()));
    assert!(new_get_object_reader_from_reader(source, ObjectInfo::default(), &passing, Vec::new()).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn blocking_readers_over_async_streams_read_and_close() {
    let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let source: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(std::io::Cursor::new(b"payload".to_vec()));
    let reader = new_get_object_reader_from_reader(source, ObjectInfo::default(), &ObjectOptions::default(), vec![cleanup_log(&log, "closed")]).await.expect("reader");
    let outcome = tokio::task::spawn_blocking(move || {
        let mut body = Vec::new();
        let mut synchronous = SyncGetObjectReader(reader);
        std::io::Read::read_to_end(&mut synchronous, &mut body).expect("read");
        s3lite_kernel::internal::ioutil::IoCloser::close(&mut synchronous).expect("close");
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut SyncIoReader(Box::new(std::io::Cursor::new(b"raw".to_vec()))), &mut raw).expect("read raw");
        (body, raw)
    })
    .await
    .expect("blocking task");
    assert_eq!(outcome, (b"payload".to_vec(), b"raw".to_vec()));
    assert_eq!(*log.lock(), vec!["closed"]);
}

#[tokio::test]
async fn disk_infos_keep_their_place_and_leave_out_drives_that_are_missing() {
    assert_eq!(get_disk_infos(&[None, None]).await.len(), 2);
    assert!(get_disk_infos(&[]).await.is_empty());
    assert!(get_disk_infos(&[None]).await.iter().all(Option::is_none));
}

#[test]
fn the_compression_filter_reads_the_configuration_of_the_node() {
    let state = AppState::new();
    let text = headers(&[("content-type", "text/plain")]);
    assert!(!is_compressible(state.host_ports(), &text, "a.txt"), "compression is off by default");
    *state.cells.cfg.compress_config.write() = compression(true, &[], &[]);
    assert!(is_compressible(state.host_ports(), &text, "a.txt"));
    assert!(!is_compressible(state.host_ports(), &text, "a.zip"));
}

#[test]
fn the_index_of_a_compressed_part_is_sealed_once_and_again_on_demand() {
    let customer_key = vec![0x42u8; 32];
    let object_key = crypto::generate_key(&customer_key, None);
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = calls.clone();
    let mut sealed = compression_index_encrypter(object_key, Box::new(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        b"index bytes".to_vec()
    }));
    let first = sealed();
    let second = sealed();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "the index is asked once");
    assert!(first.len() > b"index bytes".len() && !first.windows(11).any(|window| window == b"index bytes".as_slice()), "the bytes are sealed");
    assert_eq!(first.len(), second.len());
}

#[tokio::test]
async fn the_index_of_a_compress_stream_is_the_same_for_every_caller() {
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(vec![b'a'; 1000])), 1000, false);
    s3lite_rt::io::read_all(&mut stream.reader).await.expect("compressed");
    assert_eq!((stream.index)(), (stream.index)());
}

/// Reads the whole blocking reader, then closes it.
fn drain_and_close(reader: Box<dyn s3lite_rt::io::ReadCloser>) -> Vec<u8> {
    let mut stored = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let count = reader.read_into(&mut buffer).expect("read");
        if count == 0 {
            break;
        }
        stored.extend_from_slice(&buffer[..count]);
    }
    reader.close().expect("close");
    stored
}

#[tokio::test(flavor = "multi_thread")]
async fn the_blocking_compress_reader_hands_out_the_stream_and_closes_it() {
    let data = vec![b'z'; 100_000];
    let (reader, mut index) = new_s2_compress_reader(Box::new(std::io::Cursor::new(data.clone())), data.len() as i64, false);
    let stored = tokio::task::spawn_blocking(move || drain_and_close(reader)).await.expect("blocking task");
    assert!(!stored.is_empty() && stored.len() < data.len());
    assert!(index().is_empty(), "no index below the minimum size");
}
