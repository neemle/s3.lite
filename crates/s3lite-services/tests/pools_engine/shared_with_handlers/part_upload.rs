use crate::env::*;
use s3lite_services::prelude::*;
use s3lite_services::s3_client as s3client;
use s3lite_admin_types as admin_types;
use anyhow::{Error, anyhow};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::pkg::env;
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3lite_services::cmd::{
    AppState, ExpiryBatch, ILM_INCOMPLETE_ERROR, ORCHESTRATED, ServerHTTPAPIStats,
    ServerHTTPStats, ServerProperties, UserAgent, VERSION, ZipIn, bootstrap_trace,
    bootstrap_trace_msg, bosh_marker_present, bucket_drive_state, config_retriable_errors,
    container_marker_present, copy_rewrites_object_data, delete_object_versions, get_helm_version,
    get_user_agent, heal_bucket_local, host_stats, is_dcos, is_kubernetes, is_pcf_tile,
    is_remote_tagging_not_found, is_source_build, list_buckets_local, make_bucket_local,
    multipart_checksum_type, parse_request_token, prepare_multipart_checksum_reader,
    recreate_missing_bucket, srv_version_to_release_time,
};
use std::sync::Arc;
use s3lite_types::cmd::{BucketOptions, InsufficientReadQuorum, StorageError};
use s3lite_etcd::cmd::ConfigError;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectOptions};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use s3lite_types::domain::types::{ErasureError, PeerError};
use std::collections::HashMap;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
use crate::object_pool::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::CopyObjectPlan;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use crate::shared_with_handlers::bucket_that::{embed_file_in_zip, versioned};
use crate::shared_with_handlers::constants::CRC32_HEADER;
use crate::shared_with_handlers::kept_sink::KeptSink;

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

pub(super) fn options(version_id: &str, versioned: bool) -> ObjectOptions {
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
        metadata.insert(hash::SRV_MULTIPART_CHECKSUM.get().to_string(), algorithm.to_string());
    }
    if !kind.is_empty() {
        metadata.insert(hash::SRV_MULTIPART_CHECKSUM_TYPE.get().to_string(), kind.to_string());
    }
    metadata
}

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

pub(super) fn at(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

/// The bytes of an archive of a directory and two files, and what the writer did after it was closed.
pub(super) fn exports_bytes() -> Vec<u8> {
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

pub(super) fn exports_archive() -> ZipIn {
    ZipIn::new(exports_bytes()).unwrap()
}
