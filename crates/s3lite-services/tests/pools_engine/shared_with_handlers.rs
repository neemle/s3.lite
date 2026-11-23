//! The helpers the services share with the handlers: the events of the start of the node, the errors a start retries, the
//! checks of the copy and of the multipart checksums, the zip streams of the admin exports, the user agent and the checks of
//! the deployment (container, orchestrator, helm chart), and the bucket calls on the drives of the node.
use anyhow::Error;
use s3lite_services::s3_client as s3client;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::pkg::env;
use anyhow::Result;
use crate::env::settings;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::AuthPorts;
use s3lite_metacache::host::MetacacheHost;
use s3lite_notify::internal::event::target;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{BucketMetadataRegistry, ZipOut, batch};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, TierLookup};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3lite_services::cmd::host_stats;
use s3lite_services::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use s3lite_etcd::cmd::ConfigError;
use s3lite_ports::cmd::DeleteBucketOptions;
use s3lite_types::reloc::usage::DeletedObject;
use s3lite_types::domain::types::ErasureError;
use s3lite_services::cmd::ExpiryBatch;
use std::collections::HashMap;
use s3lite_services::cmd::ILM_INCOMPLETE_ERROR;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_ports::cmd::MARK_DELETE;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::cmd::ORCHESTRATED;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_types::domain::types::PeerError;
use s3lite_services::cmd::ServerHTTPAPIStats;
use s3lite_services::cmd::ServerHTTPStats;
use s3lite_services::cmd::ServerProperties;
use s3lite_types::cmd::StorageError;
use s3lite_services::cmd::UserAgent;
use s3lite_services::cmd::VERSION;
use s3lite_services::cmd::ZipIn;
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
use s3lite_services::cmd::bootstrap_trace;
use s3lite_services::cmd::bootstrap_trace_msg;
use s3lite_services::cmd::bosh_marker_present;
use s3lite_services::cmd::bucket_drive_state;
use s3lite_services::cmd::config_retriable_errors;
use s3lite_services::cmd::container_marker_present;
use s3lite_services::cmd::copy_rewrites_object_data;
use s3lite_services::cmd::delete_object_versions;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_services::cmd::get_helm_version;
use s3lite_services::cmd::get_user_agent;
use s3lite_services::cmd::heal_bucket_local;
use s3lite_services::cmd::is_dcos;
use s3lite_services::cmd::is_kubernetes;
use s3lite_services::cmd::is_pcf_tile;
use s3lite_services::cmd::is_remote_tagging_not_found;
use s3lite_services::cmd::is_source_build;
use s3lite_services::cmd::list_buckets_local;
use s3lite_services::cmd::make_bucket_local;
use s3lite_services::cmd::multipart_checksum_type;
use s3lite_services::cmd::parse_request_token;
use s3lite_services::cmd::prepare_multipart_checksum_reader;
use s3lite_services::cmd::recreate_missing_bucket;
use s3lite_services::cmd::srv_version_to_release_time;
use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
use crate::object_pool::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::CopyObjectPlan;
use s3lite_types::reloc::usage::ObjectV;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

// ----------------------------------------------------------------------------------------------- the start of the node

#[tokio::test]
async fn a_bootstrap_event_is_recorded_and_goes_to_a_subscriber_of_the_bootstrap_trace() {
    let app = AppState::new();
    *app.cells.rt.local_node_name.write() = "node-1".to_string();

    bootstrap_trace_msg(&app, "nobody listens yet");
    assert_eq!(bootstrap_trace(&app, "formatting the drives", async { 7 }).await, 7, "the worker's result is handed back");
    assert_eq!(app.tele.bootstrap_tracer.events().len(), 2, "the events are kept for a subscriber that comes later");

    let (sender, mut receiver) = tokio::sync::mpsc::channel::<TraceInfo>(8);
    let stop = tokio_util::sync::CancellationToken::new();
    app.tele.trace.subscribe(TRACE_BOOTSTRAP, sender, stop.clone(), None).unwrap();

    bootstrap_trace_msg(&app, "object layer is ready");
    let sent = receiver.recv().await.unwrap();
    assert_eq!((sent.trace_type, sent.node_name.as_str(), sent.func_name.as_str()), (TRACE_BOOTSTRAP, "node-1", "BOOTSTRAP"));
    assert!(sent.message.ends_with(" object layer is ready"), "{}", sent.message);

    assert_eq!(bootstrap_trace(&app, "loading the configuration", async { "done" }).await, "done");
    let sent = receiver.recv().await.unwrap();
    assert!(sent.message.contains(" loading the configuration (duration: "), "{}", sent.message);
    assert!(sent.message.ends_with(')'));

    let recorded = app.tele.bootstrap_tracer.events();
    assert_eq!(recorded.len(), 4);
    assert_eq!(recorded[3], sent, "what is published is what is recorded");
    stop.cancel();
}

#[test]
fn the_errors_of_a_start_that_may_clear_up_are_retried_and_the_others_are_not() {
    assert!(!config_retriable_errors(None));
    let retried: Vec<Error> = vec![
        anyhow!("Server not initialized, please try again"),
        Error::new(PeerError::ServerNotInitialized),
        Error::new(StorageError::DiskNotFound),
        Error::new(ConfigError::NotFound),
        anyhow!("context deadline exceeded"),
        Error::new(ErasureError::WriteQuorum),
        Error::new(ErasureError::ReadQuorum),
        anyhow!("unexpected EOF"),
        Error::new(InsufficientWriteQuorum::default()),
        s3lite_errkit::ErrorSet::join([Some(Error::new(InsufficientReadQuorum::default()))]).unwrap(),
        Error::new(StorageError::FileNotFound),
        Error::new(StorageError::VolumeNotFound),
        anyhow!("i/o timeout"),
    ];
    for error in &retried {
        assert!(config_retriable_errors(Some(error)), "{error:#}");
    }
    for error in [anyhow!("access denied"), Error::new(StorageError::FaultyDisk)] {
        assert!(!config_retriable_errors(Some(&error)), "{error:#}");
    }
}

// ------------------------------------------------------------------------------------------------ copy, tagging, tokens

fn options(version_id: &str, versioned: bool) -> ObjectOptions {
    ObjectOptions { version_id: version_id.to_string(), versioned, ..Default::default() }
}

#[test]
fn a_copy_rewrites_the_data_unless_only_the_metadata_of_a_version_changes() {
    let unversioned_source = options("", false);
    let rewrite_plan = ObjectOptions { copy_plan: Some(Arc::new(CopyObjectPlan { pool_idx: 0, rewrite: true })), ..options("v1", true) };
    let keep_plan = ObjectOptions { copy_plan: Some(Arc::new(CopyObjectPlan { pool_idx: 0, rewrite: false })), ..options("v1", false) };

    assert!(copy_rewrites_object_data(false, &unversioned_source, &options("v1", false)), "a copy of more than the metadata rewrites");
    assert!(copy_rewrites_object_data(true, &unversioned_source, &rewrite_plan), "the plan asks for a rewrite");
    assert!(!copy_rewrites_object_data(true, &options("v1", true), &keep_plan), "the plan does not ask: the same version is updated in place");

    assert!(!copy_rewrites_object_data(true, &options("v1", true), &options("v1", true)), "in-place update of the addressed version");
    assert!(!copy_rewrites_object_data(true, &options("", false), &options("", false)), "in-place update of an unversioned object");
    assert!(!copy_rewrites_object_data(true, &options("v1", false), &options("", true)), "a new version references the data");

    assert!(copy_rewrites_object_data(true, &options("v0", false), &options("v1", false)), "another version of an unversioned target");
    assert!(copy_rewrites_object_data(true, &options("", true), &options("", true)), "a versioned target without a version to address");
}

#[test]
fn a_remote_that_does_not_have_the_tags_is_told_from_one_that_failed() {
    let remote_error = |code: &str| Error::new(s3client::ErrorResponse { code: code.to_string(), ..Default::default() });
    assert!(!is_remote_tagging_not_found(None));
    assert!(is_remote_tagging_not_found(Some(&remote_error("NoSuchKey"))));
    assert!(is_remote_tagging_not_found(Some(&remote_error("NoSuchVersion"))));
    assert!(!is_remote_tagging_not_found(Some(&remote_error("AccessDenied"))));
    assert!(!is_remote_tagging_not_found(Some(&anyhow!("connection reset"))), "an error without a response of the remote");
}

#[test]
fn a_request_token_carries_the_node_it_goes_to_after_the_separator() {
    assert_eq!(parse_request_token("token:3"), ("token".to_string(), 3));
    assert_eq!(parse_request_token("token:0"), ("token".to_string(), 0));
    assert_eq!(parse_request_token("token:-1"), ("token".to_string(), -1));
    assert_eq!(parse_request_token(""), (String::new(), -1));
    assert_eq!(parse_request_token("token"), ("token".to_string(), -1), "no separator");
    assert_eq!(parse_request_token("token:node"), ("token:node".to_string(), -1), "the node is not a number");
    assert_eq!(parse_request_token("a:b:3"), ("a:b:3".to_string(), -1), "only the part after the first separator is the node");
}

// ---------------------------------------------------------------------------------------------------- the wire types

#[test]
fn the_http_statistics_and_the_properties_of_a_server_keep_their_wire_names() {
    let stats = ServerHTTPStats {
        s3_requests_in_queue: 2,
        s3_requests_incoming: 9,
        total_s3_rejected_auth: 4,
        current_s3_requests: ServerHTTPAPIStats { api_stats: HashMap::from([("GetObject".to_string(), 3)]) },
        ..Default::default()
    };
    let json = serde_json::to_value(&stats).unwrap();
    let mut names: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort_unstable();
    let mut expected = [
        "currentS3Requests", "s3RequestsInQueue", "s3RequestsIncoming", "totalS34xxErrors", "totalS35xxErrors", "totalS3Canceled", "totalS3Errors",
        "totalS3RejectedAuth", "totalS3RejectedHeader", "totalS3RejectedInvalid", "totalS3RejectedTime", "totalS3Requests",
    ];
    expected.sort_unstable();
    assert_eq!(names, expected);
    assert_eq!(json["currentS3Requests"]["apiStats"]["GetObject"], 3);
    let back: ServerHTTPStats = serde_json::from_value(json).unwrap();
    assert_eq!((back.s3_requests_in_queue, back.s3_requests_incoming, back.total_s3_rejected_auth), (2, 9, 4));
    assert_eq!(back.current_s3_requests.api_stats["GetObject"], 3);

    let properties = ServerProperties { uptime: 5, version: "v1".to_string(), commit_id: "abc".to_string(), deployment_id: "dep".to_string(), region: "us".to_string(), sqsarn: vec!["arn:1".to_string()] };
    let json = serde_json::to_value(&properties).unwrap();
    let mut names: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["commitID", "deploymentID", "region", "sqsARN", "uptime", "version"]);
    assert_eq!(serde_json::from_value::<ServerProperties>(json).unwrap().sqsarn, ["arn:1"]);
}

// -------------------------------------------------------------------------------------------- the checksum of multipart parts

fn metadata(algorithm: &str, kind: &str) -> HashMap<String, String> {
    let mut metadata = HashMap::new();
    if !algorithm.is_empty() {
        metadata.insert(hash::SRV_MULTIPART_CHECKSUM.to_string(), algorithm.to_string());
    }
    if !kind.is_empty() {
        metadata.insert(hash::SRV_MULTIPART_CHECKSUM_TYPE.to_string(), kind.to_string());
    }
    metadata
}

const CRC32_HEADER: &str = "x-amz-checksum-crc32";

fn part_reader() -> hash::Reader {
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(Vec::<u8>::new()))));
    hash::new_reader(&Ctx::background(), source, hash::Options { size: 0, actual_size: 0, ..Default::default() }).unwrap()
}

/// A reader of a part whose client announced a checksum of `size` zero bytes in `header`.
fn part_reader_with(header: &str, size: usize) -> hash::Reader {
    use base64::Engine as _;
    let reader = part_reader();
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::HeaderName::from_bytes(header.as_bytes()).unwrap(), base64::engine::general_purpose::STANDARD.encode(vec![0u8; size]).parse().unwrap());
    reader.add_checksum_no_trailer(&headers, true).unwrap();
    reader
}

#[test]
fn the_checksum_a_multipart_upload_was_created_with_is_read_from_its_metadata() {
    assert_eq!(multipart_checksum_type(&metadata("", "")), (hash::CHECKSUM_NONE, false), "no algorithm was recorded");
    assert_eq!(multipart_checksum_type(&metadata("CRC32", "")), (hash::CHECKSUM_CRC32, true));
    assert_eq!(multipart_checksum_type(&metadata("crc32c", "FULL_OBJECT")), (hash::CHECKSUM_CRC32_C, true), "the flags of the type are not part of the base type");
    assert_eq!(multipart_checksum_type(&metadata("SHA256", "COMPOSITE")), (hash::CHECKSUM_SHA256, true));
    let (unknown, recorded) = multipart_checksum_type(&metadata("BOGUS", ""));
    assert!(recorded && !unknown.is_set(), "an algorithm that is not known is recorded, and not usable");
    let (wrong_kind, recorded) = multipart_checksum_type(&metadata("CRC32", "SIDEWAYS"));
    assert!(recorded && !wrong_kind.is_set());
}

#[test]
fn a_part_of_an_upload_without_a_checksum_is_left_as_it_is() {
    let reader = part_reader();
    prepare_multipart_checksum_reader(&reader, &metadata("", ""), "bucket", "object").unwrap();
    assert!(!reader.server_side_checksum_type().is_set());
    let announcing = part_reader_with(CRC32_HEADER, 4);
    prepare_multipart_checksum_reader(&announcing, &metadata("", ""), "bucket", "object").unwrap();
    assert!(!announcing.server_side_checksum_type().is_set(), "nothing is computed for an upload that was made without a checksum");
}

#[test]
fn a_part_without_a_checksum_gets_the_hasher_of_the_upload() {
    let reader = part_reader();
    prepare_multipart_checksum_reader(&reader, &metadata("CRC32", ""), "bucket", "object").unwrap();
    assert_eq!(reader.server_side_checksum_type(), hash::CHECKSUM_CRC32);
    // a second preparation sees the hasher that is there and adds nothing
    prepare_multipart_checksum_reader(&reader, &metadata("CRC32", ""), "bucket", "object").unwrap();
    assert_eq!(reader.server_side_checksum_type(), hash::CHECKSUM_CRC32);
    let error = prepare_multipart_checksum_reader(&reader, &metadata("SHA256", ""), "bucket", "object").unwrap_err();
    assert!(error.downcast_ref::<InvalidArgument>().is_some(), "the hasher of another algorithm is a mismatch: {error:#}");
}

#[test]
fn a_part_whose_checksum_is_of_the_algorithm_of_the_upload_is_accepted_and_another_is_refused() {
    let matching = part_reader_with(CRC32_HEADER, 4);
    prepare_multipart_checksum_reader(&matching, &metadata("CRC32", ""), "bucket", "object").unwrap();
    assert_eq!(matching.server_side_checksum_type(), hash::CHECKSUM_NONE, "the checksum of the client is checked, nothing else is computed");

    let other = part_reader_with("x-amz-checksum-sha256", 32);
    let error = prepare_multipart_checksum_reader(&other, &metadata("CRC32", ""), "the-bucket", "the-object").unwrap_err();
    let refused = error.downcast_ref::<InvalidArgument>().expect("an invalid argument");
    assert_eq!((refused.bucket.as_str(), refused.object.as_str()), ("the-bucket", "the-object"));
    let text = format!("{error:#}");
    assert!(text.contains("checksum missing, want \"CRC32\", got \"SHA256\""), "{text}");
}

#[test]
fn an_upload_with_an_algorithm_that_cannot_be_used_refuses_every_part() {
    for reader in [part_reader(), part_reader_with(CRC32_HEADER, 4)] {
        let error = prepare_multipart_checksum_reader(&reader, &metadata("BOGUS", ""), "bucket", "object").unwrap_err();
        assert!(error.downcast_ref::<InvalidArgument>().is_some(), "{error:#}");
        assert!(format!("{error:#}").contains("want \"BOGUS\""), "{error:#}");
    }
}

// -------------------------------------------------------------------------------------------------------- the zip streams

/// A sink whose bytes the test keeps.
#[derive(Clone, Default)]
struct KeptSink(Arc<parking_lot::Mutex<Vec<u8>>>);

impl Write for KeptSink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A sink that refuses everything.
struct ClosedSink;

impl Write for ClosedSink {
    fn write(&mut self, _data: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "sink closed"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "sink closed"))
    }
}

/// A source that fails on the first read.
struct FailingSource;

impl Read for FailingSource {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "source lost"))
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

/// The bytes of an archive of a directory and two files, and what the writer did after it was closed.
fn exports_bytes() -> Vec<u8> {
    let sink = KeptSink::default();
    let mut zip = ZipOut::new(Box::new(sink.clone()));
    zip.add("config/", 0o755, at(1_700_000_000), &mut std::io::empty()).unwrap();
    zip.add("config/settings.json", 0o640, at(1_700_000_000), &mut std::io::Cursor::new(b"{\"a\":1}".to_vec())).unwrap();
    embed_file_in_zip(&mut zip, "profile.bin", &[1, 2, 3, 4], FileMode(0o600)).unwrap();
    zip.close().unwrap();
    zip.close().unwrap();
    let after_close = zip.add("late.txt", 0o644, at(1_700_000_000), &mut std::io::empty()).unwrap_err();
    assert_eq!(after_close.to_string(), "zip: writer closed");
    sink.0.lock().clone()
}

fn exports_archive() -> ZipIn {
    ZipIn::new(exports_bytes()).unwrap()
}

#[test]
fn the_names_and_sizes_of_a_zip_stream_are_read_back() {
    let mut archive = exports_archive();
    let mut names = archive.names();
    names.sort();
    assert_eq!(names, ["config/", "config/settings.json", "profile.bin"]);
    assert_eq!(archive.size("config/settings.json"), 7);
    assert_eq!(archive.size("profile.bin"), 4);
    assert_eq!(archive.size("absent"), 0, "the size of a missing entry is zero");
}

#[test]
fn the_modes_times_and_content_of_a_zip_stream_are_read_back() {
    let mut archive = exports_archive();
    let mut settings = archive.open("config/settings.json").unwrap();
    assert_eq!(settings.compression(), zip::CompressionMethod::Deflated);
    assert_eq!(settings.unix_mode().unwrap() & 0o777, 0o640);
    let modified = settings.last_modified().unwrap();
    assert_eq!((modified.year(), modified.month(), modified.day(), modified.hour(), modified.minute(), modified.second()), (2023, 11, 14, 22, 13, 20));
    let mut text = String::new();
    settings.read_to_string(&mut text).unwrap();
    assert_eq!(text, "{\"a\":1}");
    drop(settings);

    let directory = archive.open("config/").unwrap();
    assert!(directory.is_dir());
    assert_eq!(directory.unix_mode().unwrap() & 0o777, 0o755);
    drop(directory);

    let mut profile = archive.open("profile.bin").unwrap();
    assert_eq!(profile.unix_mode().unwrap() & 0o777, 0o600);
    let mut content = Vec::new();
    profile.read_to_end(&mut content).unwrap();
    assert_eq!(content, [1, 2, 3, 4]);
}

#[test]
fn a_time_a_zip_cannot_hold_is_stored_as_the_earliest_it_can() {
    let sink = KeptSink::default();
    let mut zip = ZipOut::new(Box::new(sink.clone()));
    let before_dos_epoch = at(0);
    let year_one = Timestamp::default();
    let before_our_era = Timestamp(chrono::DateTime::from_timestamp(-70_000_000_000, 0).unwrap());
    let after_the_last_year = Timestamp(chrono::DateTime::from_timestamp(64_000_000_000, 0).unwrap());
    for (name, time) in [("epoch", before_dos_epoch), ("year-one", year_one), ("bc", before_our_era), ("far-future", after_the_last_year)] {
        zip.add(name, 0o644, time, &mut std::io::empty()).unwrap();
    }
    zip.close().unwrap();
    let mut archive = ZipIn::new(sink.0.lock().clone()).unwrap();
    for name in ["epoch", "year-one", "far-future"] {
        let entry = archive.open(name).unwrap();
        let modified = entry.last_modified().unwrap();
        assert_eq!((modified.year(), modified.month(), modified.day(), modified.hour(), modified.minute(), modified.second()), (1980, 1, 1, 0, 0, 0), "{name}");
    }
    let entry = archive.open("bc").unwrap();
    assert_eq!(entry.last_modified().unwrap().year(), 1980, "a year before the era has no number in a zip: the earliest year is stored");
}

#[test]
fn an_entry_that_is_missing_from_an_uploaded_zip_is_not_found_and_something_else_is_not_a_zip() {
    let sink = KeptSink::default();
    let mut zip = ZipOut::new(Box::new(sink.clone()));
    zip.add("present", 0o644, at(1_700_000_000), &mut std::io::empty()).unwrap();
    zip.close().unwrap();
    let mut archive = ZipIn::new(sink.0.lock().clone()).unwrap();
    assert_eq!(archive.size("present"), 0, "an empty entry");
    let error = archive.open("absent").expect_err("a missing entry is an error");
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::NotFound), "{error:#}");
    assert!(error.to_string().contains("open absent: file does not exist"), "{error:#}");

    assert!(ZipIn::new(b"this is not a zip".to_vec()).is_err());
    assert!(ZipIn::new(Vec::new()).is_err());
}

#[test]
fn an_entry_of_an_uploaded_zip_that_cannot_be_read_is_an_error_that_is_not_a_missing_entry() {
    let mut bytes = exports_bytes();
    assert_eq!(&bytes[..4], b"PK", "the first entry starts with the signature of a local header");
    bytes[..4].copy_from_slice(b"JUNK");
    let mut archive = ZipIn::new(bytes).expect("the central directory is intact");
    let error = archive.open("config/").expect_err("the header of the entry is damaged");
    assert!(!s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::NotFound), "{error:#}");
    assert_eq!(archive.size("config/"), 0, "the size of an entry that cannot be read is zero");
    assert!(archive.open("profile.bin").is_ok(), "the other entries are fine");
}

#[test]
fn a_zip_stream_reports_a_sink_that_fails_and_a_source_that_fails() {
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.add("dir/", 0o755, at(1_700_000_000), &mut std::io::empty()).is_err(), "a directory entry is written to the sink");
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.add("file", 0o644, at(1_700_000_000), &mut std::io::Cursor::new(vec![1, 2, 3])).is_err(), "a file entry is written to the sink");
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.close().is_err(), "the central directory is written to the sink");
    assert!(closed.close().is_ok(), "the archive is gone after the first close, whatever it came to");

    let mut zip = ZipOut::new(Box::new(KeptSink::default()));
    let error = zip.add("file", 0o644, at(1_700_000_000), &mut FailingSource).unwrap_err();
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::ConnectionReset), "{error:#}");
}

// ------------------------------------------------------------------------------------- the deployment and the user agent

/// The variables the deployment checks read; the guard sets some of them and puts the environment back.
const DEPLOYMENT_VARIABLES: [&str; 7] = [
    "MESOS_CONTAINER_NAME",
    "MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION",
    "KUBERNETES_SERVICE_HOST",
    "S3LITE_OPERATOR_VERSION",
    "S3LITE_VSPHERE_PLUGIN_VERSION",
    "S3LITE_PCF_TILE_VERSION",
    "S3LITE_ACCESS_KEY_FILE",
];

struct DeploymentEnvironment {
    _serialized: parking_lot::MutexGuard<'static, ()>,
}

impl DeploymentEnvironment {
    /// Only the given variables are set of the ones the deployment checks read.
    fn with(variables: &[(&str, &str)]) -> DeploymentEnvironment {
        let serialized = env::lock_set_env();
        // The decision of an orchestrated process is taken once; take it before the variables change.
        let _ = *ORCHESTRATED;
        // SAFETY: the variables are read by the deployment checks only, and the lock above serializes the tests that set them.
        unsafe {
            for name in DEPLOYMENT_VARIABLES {
                std::env::remove_var(name);
            }
            for (name, value) in variables {
                std::env::set_var(name, value);
            }
        }
        DeploymentEnvironment { _serialized: serialized }
    }
}

impl Drop for DeploymentEnvironment {
    fn drop(&mut self) {
        // SAFETY: as in `with`: the lock is still held.
        unsafe {
            for name in DEPLOYMENT_VARIABLES {
                std::env::remove_var(name);
            }
        }
    }
}

/// A file in the temporary directory that is removed with the guard.
struct TempFile(PathBuf);

impl TempFile {
    fn with(tag: &str, content: &[u8]) -> TempFile {
        let path = std::env::temp_dir().join(format!("s3lite-shared-{}-{tag}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        TempFile(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn absent_path(tag: &str) -> String {
    let path = std::env::temp_dir().join(format!("s3lite-shared-{}-{tag}-absent", std::process::id()));
    assert!(!Path::new(&path).exists());
    path.to_str().unwrap().to_string()
}

#[test]
fn the_user_agent_lists_the_orchestration_the_node_is_deployed_by() {
    let labels = TempFile::with("labels-orchestration", b"app=\"storage\"\nchart=\"s3lite-1.2.3\"\n");
    let _environment = DeploymentEnvironment::with(&[
        ("MESOS_CONTAINER_NAME", "container-1"),
        ("MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION", "7.0"),
        ("KUBERNETES_SERVICE_HOST", "10.0.0.1"),
        ("S3LITE_OPERATOR_VERSION", "4.1"),
        ("S3LITE_VSPHERE_PLUGIN_VERSION", "2.2"),
        ("S3LITE_PCF_TILE_VERSION", "3.3"),
    ]);
    let mut everything = UserAgent::default();
    everything.push_orchestration_versions(labels.path());
    assert_eq!(everything.text, " universe-7.0 helm-s3lite-1.2.3 operator-4.1 vsphere-plugin-2.2 pcf-tile-3.3");

    let mut platform = UserAgent::default();
    platform.push_platform("erasure");
    let expected_start = format!("{SRV_UA_NAME} ({}; {}; erasure", std::env::consts::OS, std::env::consts::ARCH);
    assert!(platform.text.starts_with(&expected_start), "{}", platform.text);
    assert!(platform.text.contains("; dcos; kubernetes"), "{}", platform.text);
    assert!(platform.text.contains("; source"), "a development build is a source build: {}", platform.text);
}

#[test]
fn the_user_agent_of_a_node_outside_an_orchestration_has_no_versions_of_one() {
    {
        let _environment = DeploymentEnvironment::with(&[]);
        let mut none = UserAgent::default();
        none.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(none.text, "");
    }
    {
        let _environment = DeploymentEnvironment::with(&[("KUBERNETES_SERVICE_HOST", "10.0.0.1"), ("S3LITE_OPERATOR_VERSION", "4.1")]);
        let mut operator_only = UserAgent::default();
        operator_only.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(operator_only.text, " operator-4.1", "no chart, no plugin");
    }
    {
        let _environment = DeploymentEnvironment::with(&[("S3LITE_PCF_TILE_VERSION", "3.3")]);
        let mut pcf = UserAgent::default();
        pcf.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(pcf.text, " pcf-tile-3.3");
    }
    let _environment = DeploymentEnvironment::with(&[]);
    let mut platform = UserAgent::default();
    platform.push_platform("");
    assert!(platform.text.starts_with(&format!("{SRV_UA_NAME} ({}; {}", std::env::consts::OS, std::env::consts::ARCH)), "{}", platform.text);
    assert!(!platform.text.contains("; dcos") && !platform.text.contains("; kubernetes"), "{}", platform.text);
    assert!(!platform.text.contains(";;") && !platform.text.contains("; ;"), "{}", platform.text);
}

#[test]
fn the_user_agent_describes_the_cpu_when_the_host_names_it() {
    let mut known = UserAgent::default();
    known.push_cpu(Some(host_stats::CpuModel {
        total_cpus: 2,
        total_cores: 8,
        vendor: "GenuineVendor".to_string(),
        family: "6".to_string(),
        model: "85".to_string(),
        stepping: "7".to_string(),
        model_name: "Example CPU".to_string(),
    }));
    assert_eq!(known.text, " CPU (total_cpus:2, total_cores:8; vendor:GenuineVendor; family:6; model:85; stepping:7; model_name:Example CPU)");
    let mut unknown = UserAgent::default();
    unknown.push_cpu(None);
    assert_eq!(unknown.text, "");
}

#[test]
fn the_user_agent_of_the_node_names_the_product_the_mode_and_the_build() {
    let _environment = DeploymentEnvironment::with(&[]);
    let agent = get_user_agent("erasure");
    assert!(agent.starts_with(&format!("{SRV_UA_NAME} (")), "{agent}");
    assert!(agent.contains("; erasure"), "{agent}");
    assert!(agent.contains(&format!(" {VERSION} {RELEASE_TAG} {COMMIT_ID}")), "{agent}");
    assert!(agent.ends_with(')'), "{agent}");
}

#[test]
fn the_helm_chart_version_is_read_from_the_labels_of_the_pod() {
    let quoted = TempFile::with("labels-quoted", b"app=\"storage\"\nchart=\"s3lite-1.2.3\"\nrelease=\"x\"\n");
    assert_eq!(get_helm_version(quoted.path()), "s3lite-1.2.3");
    let bare = TempFile::with("labels-bare", b"chart=s3lite-4.5.6\n");
    assert_eq!(get_helm_version(bare.path()), "s3lite-4.5.6");
    let without_chart = TempFile::with("labels-without-chart", b"app=\"storage\"\nrelease=\"x\"\n");
    assert_eq!(get_helm_version(without_chart.path()), "");
    let empty = TempFile::with("labels-empty", b"");
    assert_eq!(get_helm_version(empty.path()), "");
    let unreadable = TempFile::with("labels-binary", b"\xff\xfe\nchart=\"never-read\"\n");
    assert_eq!(get_helm_version(unreadable.path()), "", "the first line is not text: the file is not read further");
    assert_eq!(get_helm_version(&absent_path("labels-absent")), "", "a node without helm");
    assert_eq!(get_helm_version("/proc/self/labels\0with-a-nul"), "", "a path that cannot be opened is logged and not a chart");
}

#[test]
fn a_container_is_found_by_the_files_of_its_runtime_or_by_the_variables_of_its_image() {
    let marker = TempFile::with("container-marker", b"");
    let absent = absent_path("container-absent");
    {
        let _environment = DeploymentEnvironment::with(&[]);
        assert!(container_marker_present(&[marker.path()]));
        assert!(container_marker_present(&[absent.as_str(), marker.path()]), "the second runtime file is enough");
        assert!(!container_marker_present(&[absent.as_str(), absent.as_str()]), "no file and no variable of the image");
        assert!(!container_marker_present(&[absent.as_str(), "/dev/null/not-a-directory", absent.as_str()]), "the last error is the one that counts: a missing file");
        assert!(!container_marker_present(&[absent.as_str(), "/proc/self/labels\0with-a-nul"]), "a file that cannot be asked about is logged and is no container");
    }
    let _environment = DeploymentEnvironment::with(&[("S3LITE_ACCESS_KEY_FILE", "/run/secrets/access-key")]);
    assert!(container_marker_present(&[absent.as_str(), absent.as_str()]), "the image names its secret files");
    assert!(!container_marker_present(&[absent.as_str(), "/proc/self/labels\0with-a-nul"]), "an error that is not a missing file ends the question");
}

#[test]
fn the_deployments_of_a_node_are_told_by_the_variables_of_the_platform() {
    {
        let _environment = DeploymentEnvironment::with(&[]);
        assert!(!is_dcos() && !is_kubernetes() && !is_pcf_tile());
    }
    let _environment = DeploymentEnvironment::with(&[("MESOS_CONTAINER_NAME", "c"), ("KUBERNETES_SERVICE_HOST", "10.0.0.1"), ("S3LITE_PCF_TILE_VERSION", "3")]);
    assert!(is_dcos() && is_kubernetes() && is_pcf_tile());
    assert!(is_source_build(), "the version of a development build is not a release time");
    assert!(srv_version_to_release_time("2017-09-29T19:16:56Z").is_ok());
    assert!(srv_version_to_release_time(VERSION).is_err());
}

#[test]
fn a_bosh_instance_is_found_by_its_marker_file() {
    let marker = TempFile::with("bosh-marker", b"");
    assert!(bosh_marker_present(marker.path()));
    assert!(!bosh_marker_present(&absent_path("bosh-absent")));
    assert!(!bosh_marker_present("/proc/self/labels\0with-a-nul"), "a file that cannot be asked about is logged and is no instance");
}

// ---------------------------------------------------------------------------------------------------- local bucket calls

#[test]
fn what_a_drive_answers_to_the_lookup_of_a_bucket_is_the_state_of_the_drive_for_the_heal() {
    assert_eq!(bucket_drive_state(None), admin_types::DRIVE_STATE_OK);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::DiskNotFound))), admin_types::DRIVE_STATE_OFFLINE);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::VolumeNotFound))), admin_types::DRIVE_STATE_MISSING);
    assert_eq!(bucket_drive_state(Some(&anyhow!("unexpected data on the drive"))), admin_types::DRIVE_STATE_CORRUPT);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::FaultyDisk))), admin_types::DRIVE_STATE_CORRUPT);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_made_again_only_on_the_drives_that_missed_it_and_could_take_it() {
    let server = TestServer::start("shared-recreate").await;
    let ctx = Ctx::background();
    server.make_bucket("present").await;
    let drives = server.app.infra.drives.snapshot();
    assert_eq!(drives.len(), 4);

    // The drives are said to miss a bucket that is there: it cannot be made again and the state stays.
    let all_missing = vec![admin_types::DRIVE_STATE_MISSING; drives.len()];
    assert_eq!(recreate_missing_bucket(&drives, &ctx, "present", &all_missing).await, all_missing);

    // Two of the drives lost it: they get it back, the others are not touched.
    for index in 0..4 {
        std::fs::remove_dir_all(server.drive(0, 0, index).join("present")).unwrap();
    }
    let before = vec![admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_OK, admin_types::DRIVE_STATE_OK];
    let after = recreate_missing_bucket(&drives, &ctx, "present", &before).await;
    assert_eq!(after, vec![admin_types::DRIVE_STATE_OK; 4]);
    let made = (0..4).filter(|index| server.drive(0, 0, *index).join("present").is_dir()).count();
    assert_eq!(made, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_with_remove_leaves_alone_a_bucket_that_no_drive_has() {
    let server = TestServer::start("shared-heal-ghost").await;
    let options = admin_types::HealOpts { remove: true, ..Default::default() };
    let result = heal_bucket_local(&server.app.infra.drives, &Ctx::background(), "ghost", options, &server.app.cells.rt.sys_dirs()).await.unwrap();
    assert_eq!((result.bucket.as_str(), result.disk_count), ("ghost", 4));
    assert!(result.before.drives.iter().chain(result.after.drives.iter()).all(|drive| drive.state == admin_types::DRIVE_STATE_MISSING));
    assert_eq!(result.after.drives.len(), 4);
    assert!((0..4).all(|index| !server.drive(0, 0, index).join("ghost").exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forced_creation_of_a_bucket_tolerates_the_drives_that_have_it_and_the_loss_of_one_drive() {
    let server = TestServer::start("shared-make-forced").await;
    let ctx = Ctx::background();
    let forced = MakeBucketOptions { force_create: true, ..Default::default() };
    server.make_bucket("kept").await;
    make_bucket_local(&server.app.infra.drives, &ctx, "kept", forced.clone()).await.unwrap();

    std::fs::remove_dir_all(server.drive(0, 0, 0)).unwrap();
    make_bucket_local(&server.app.infra.drives, &ctx, "fresh", forced).await.unwrap();
    let made = (1..4).filter(|index| server.drive(0, 0, *index).join("fresh").is_dir()).count();
    assert_eq!(made, 3, "the drives that are there have the bucket; the lost one does not stop the creation");

    // A name no drive accepts is not an existing bucket: the creation fails even when it is forced.
    let refused = make_bucket_local(&server.app.infra.drives, &ctx, "ab", MakeBucketOptions { force_create: true, ..Default::default() }).await;
    assert!(refused.is_err());
}

// ------------------------------------------------------------------------------------------------ the expiry of versions

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

fn version_target(object: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

fn expiry_events(count: usize) -> Vec<lifecycle::Event> {
    vec![lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, rule_id: "expire-old".to_string(), ..Default::default() }; count]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_of_noncurrent_versions_removes_them_and_counts_what_it_could_not_remove() {
    let server = TestServer::start("shared-expiry").await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "versions", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let oldest = server.put_object_with("versions", "doc", b"one", versioned()).await;
    let newest = server.put_object_with("versions", "doc", b"two", versioned()).await;
    let incomplete = || server.app.ilm.ilm_incomplete.snapshot().values().sum::<i64>();
    assert_eq!(incomplete(), 0);

    // An existing version is removed; a version that is not there is tolerated as already gone.
    let gone = "11111111-1111-4111-8111-111111111111";
    let targets = vec![version_target("doc", &oldest.version_id), version_target("doc", gone)];
    let objects = server.objects();
    delete_object_versions(server.app, &*objects, "versions", targets, &expiry_events(2)).await;
    assert!(server.stat_object("versions", "doc", versioned_at(&oldest.version_id)).await.is_err(), "the old version is gone");
    assert!(server.stat_object("versions", "doc", versioned_at(&newest.version_id)).await.is_ok(), "the other version is untouched");
    assert_eq!(incomplete(), 0, "nothing that is gone already is an incomplete expiry");

    // A bucket that does not exist: the versions may be there, the expiry is incomplete for every one of them.
    let targets = vec![version_target("doc", &oldest.version_id), version_target("other", gone), version_target("third", gone)];
    delete_object_versions(server.app, &*objects, "no-such-bucket", targets, &expiry_events(3)).await;
    assert_eq!(incomplete(), 3, "{:?}", server.app.ilm.ilm_incomplete.snapshot());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_object_layer_answers_for_each_version_is_a_removal_or_an_expiry_that_is_not_done() {
    let server = TestServer::start("shared-expiry-settle").await;
    let events = expiry_events(4);
    let batch = ExpiryBatch { host: server.app.host_ports(), app: server.app, bucket: "versions", events: &events };
    let targets: Vec<ObjectToDelete> = (0..4).map(|index| version_target(&format!("doc-{index}"), "11111111-1111-4111-8111-111111111111")).collect();
    let deleted: Vec<DeletedObject> = targets.iter().map(|target| DeletedObject { object_name: target.object_name.clone(), version_id: target.version_id.clone(), ..Default::default() }).collect();
    let errs = vec![None, Some(Error::new(StorageError::FileNotFound)), Some(Error::new(StorageError::FileVersionNotFound)), Some(anyhow!("write quorum is lost"))];
    batch.settle(&targets, &deleted, &errs);
    let counted = server.app.ilm.ilm_incomplete.snapshot();
    assert_eq!(counted.values().sum::<i64>(), 1, "only the version that may still be there is an incomplete expiry: {counted:?}");
    assert_eq!(counted[ILM_INCOMPLETE_ERROR], 1);
}

fn versioned_at(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_was_deleted_and_is_made_again_is_listed_once_next_to_the_deleted_ones() {
    let server = TestServer::start("shared-list-deleted").await;
    let ctx = Ctx::background();
    for name in ["again", "gone", "kept"] {
        server.make_bucket(name).await;
    }
    for name in ["again", "gone"] {
        let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() };
        server.objects().delete_bucket(&ctx, name, options).await.unwrap();
    }
    // The drives are asked directly: the object layer forgets the deletion of a bucket that is made again.
    make_bucket_local(&server.app.infra.drives, &ctx, "again", MakeBucketOptions::default()).await.unwrap();

    let sys_dirs = server.app.cells.rt.sys_dirs();
    let listed = list_buckets_local(&server.app.infra.drives, &ctx, BucketOptions { deleted: true, ..Default::default() }, &sys_dirs).await.unwrap();
    let mut names: Vec<&str> = listed.iter().map(|bucket| bucket.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["again", "gone", "kept"], "every bucket is listed once");
    let gone = listed.iter().find(|bucket| bucket.name == "gone").unwrap();
    assert!(!gone.deleted.is_zero(), "a bucket that is only deleted carries the time of its deletion");
    let kept = listed.iter().find(|bucket| bucket.name == "kept").unwrap();
    assert!(kept.deleted.is_zero());
}

pub fn embed_file_in_zip(zip_writer: &mut ZipOut, name: &str, data: &[u8], file_mode: FileMode) -> Result<()> {
    // Send profiling data to zip as file
    zip_writer.add(name, file_mode.0, utc_now(), &mut std::io::Cursor::new(data))
}

