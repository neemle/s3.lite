//! The file of the failed objects of a node: what a node reads of the file it saved, and what it does with one it cannot read.
use crate::bed::pool_of;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::AuthPorts;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::bucket_replication_utils::{MRFReplicateEntries, MRFReplicateEntry};
use s3lite_service_core::cmd::hub_ports::ReplicationBacklog;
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
use crate::support::TestServer;
use std::path::PathBuf;

fn entry(bucket: &str, object: &str, retry_count: i32) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: bucket.to_string(), object: object.to_string(), retry_count, ..Default::default() }
}

/// Where the first drive keeps the file of the failed objects of this node.
fn file_of(server: &TestServer) -> PathBuf {
    let meta = pool_of(server).obj_layer.sys_dirs().meta().to_string();
    let node = server.app.cells.rt.local_node_name_hex.read().clone();
    server.drive_directory(0).join(meta).join("buckets").join(".replication").join("mrf").join(format!("{node}.bin"))
}

fn write_file(server: &TestServer, bytes: &[u8]) {
    let path = file_of(server);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn saved(entries: &[(&str, MRFReplicateEntry)]) -> Vec<u8> {
    let mut all = MRFReplicateEntries { version: 1, ..Default::default() };
    for (version, entry) in entries {
        all.entries.insert(version.to_string(), entry.clone());
    }
    all.marshal_msg(vec![1u8, 0, 1, 0]).unwrap()
}

async fn reported(server: &TestServer, bucket: &str) -> Vec<(String, String, String, i32)> {
    let mut receiver = pool_of(server).get_mrf(&Ctx::background(), bucket).await.expect("the report");
    let node = server.app.cells.rt.local_node_name.read().clone();
    let mut rows = Vec::new();
    while let Some(report) = receiver.recv().await {
        assert_eq!(report.node_name, node);
        rows.push((report.bucket, report.object, report.version_id, report.retry_count));
    }
    rows.sort();
    rows
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_failed_objects_a_node_saved_are_reported_once_per_bucket_and_the_file_is_taken() {
    let server = TestServer::start("mrf-report").await;
    let file = saved(&[("v-1", entry("one", "a", 0)), ("v-2", entry("two", "b", 1)), ("v-3", entry("one", "dir/c", 2))]);
    write_file(&server, &file);
    assert_eq!(reported(&server, "one").await, vec![("one".to_string(), "a".to_string(), "v-1".to_string(), 0), ("one".to_string(), "dir/c".to_string(), "v-3".to_string(), 2)]);
    assert!(!file_of(&server).exists(), "the file is deleted once it has been read: the entries are not reported twice");
    assert!(reported(&server, "").await.is_empty());

    write_file(&server, &file);
    assert_eq!(reported(&server, "").await.len(), 3, "no bucket asked for means every bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_with_another_header_is_left_alone_and_one_with_a_body_that_cannot_be_parsed_is_dropped() {
    let server = TestServer::start("mrf-unreadable").await;
    for (what, bytes) in [("no data", vec![1u8, 0]), ("an unknown format", vec![9, 0, 1, 0, 0x80]), ("an unknown version", vec![1, 0, 9, 0, 0x80])] {
        write_file(&server, &bytes);
        assert!(reported(&server, "").await.is_empty(), "{what}");
        assert!(file_of(&server).exists(), "{what}: the file is kept for the one who looks into it");
    }

    write_file(&server, &[1, 0, 1, 0, 0xc1, 0xc1]);
    assert!(reported(&server, "").await.is_empty(), "the entries are generated again anyway");
    assert!(!file_of(&server).exists(), "a body that cannot be parsed is dropped");
}
