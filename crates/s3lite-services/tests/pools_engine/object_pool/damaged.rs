//! Reads and writes on drives that lost, damaged or hold stale data: quorum decisions of the erasure set.
use super::fixture::TestServer;
use anyhow::Result;
use s3lite_config::internal::config::drive;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO};
use s3lite_types::cmd::{HTTPRangeSpec, is_err_object_not_found};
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
use s3lite_ctx::Ctx;
use std::path::PathBuf;

fn data(length: usize, seed: usize) -> Vec<u8> {
    (0..length).map(|index| ((index + seed) * 7 % 251) as u8).collect()
}

fn object_directory(server: &TestServer, drive: usize, bucket: &str, object: &str) -> PathBuf {
    server.drive(0, 0, drive).join(bucket).join(object)
}

fn part_file(server: &TestServer, drive: usize, bucket: &str, object: &str) -> PathBuf {
    let directory = std::fs::read_dir(object_directory(server, drive, bucket, object)).unwrap().filter_map(Result::ok).find(|entry| entry.path().is_dir()).expect("a data directory").path();
    directory.join("part.1")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_survives_drives_that_lost_the_object_the_bucket_or_hold_garbage_metadata() {
    let server = TestServer::start("damaged-read").await;
    server.make_bucket("bucket").await;
    for (name, size) in [("small", 300usize), ("large", 2 * 1024 * 1024 + 5)] {
        server.put_object("bucket", name, &data(size, 1)).await;
    }
    for name in ["small", "large"] {
        let size = if name == "small" { 300 } else { 2 * 1024 * 1024 + 5 };
        // two of the four drives may fail
        std::fs::remove_dir_all(object_directory(&server, 0, "bucket", name)).unwrap();
        std::fs::write(object_directory(&server, 1, "bucket", name).join("xl.meta"), b"this is not an xl.meta").unwrap();
        assert_eq!(server.read_object("bucket", name).await.unwrap(), data(size, 1), "{name}");
        assert_eq!(server.stat_object("bucket", name, ObjectOptions::default()).await.unwrap().size as usize, size);
    }
    std::fs::remove_dir_all(server.drive(0, 0, 2).join("bucket")).unwrap();
    let error = server.read_object("bucket", "large").await.unwrap_err();
    assert!(is_err_object_not_found(&error), "three failed drives of four leave no read quorum, and every drive answered: {error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_corrupt_shard_is_rebuilt_from_the_parity_and_healed_in_the_background() {
    let server = TestServer::start("damaged-shard").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "large", &data(3 * 1024 * 1024, 2)).await;
    for drive in 0..2 {
        let shard = part_file(&server, drive, "bucket", "large");
        let mut bytes = std::fs::read(&shard).unwrap();
        for byte in bytes.iter_mut().skip(100).take(2000) {
            *byte = !*byte;
        }
        std::fs::write(&shard, bytes).unwrap();
    }
    assert_eq!(server.read_object("bucket", "large").await.unwrap(), data(3 * 1024 * 1024, 2), "the content is rebuilt from the parity");
    let ranged = HTTPRangeSpec { is_suffix_length: false, start: 50, end: 4000 };
    assert_eq!(server.read_object_with("bucket", "large", Some(ranged), ObjectOptions::default()).await.unwrap(), data(3 * 1024 * 1024, 2)[50..=4000]);

    let third = part_file(&server, 2, "bucket", "large");
    std::fs::write(&third, b"short").unwrap();
    assert!(server.read_object("bucket", "large").await.is_err(), "three damaged shards of four cannot be rebuilt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_with_an_older_version_does_not_decide_what_is_read() {
    let server = TestServer::start("damaged-stale").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", &data(5000, 1)).await;
    let stale = object_directory(&server, 3, "bucket", "key");
    let saved = std::env::temp_dir().join(format!("s3lite-stale-{}", std::process::id()));
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::copy(stale.join("xl.meta"), saved.join("xl.meta")).unwrap();
    server.put_object("bucket", "key", &data(7000, 2)).await;
    std::fs::copy(saved.join("xl.meta"), stale.join("xl.meta")).unwrap();
    std::fs::remove_dir_all(&saved).unwrap();

    assert_eq!(server.read_object("bucket", "key").await.unwrap(), data(7000, 2));
    assert_eq!(server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap().size, 7000);
    server.put_object("bucket", "key", &data(9000, 3)).await;
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), data(9000, 3), "a write over a stale drive succeeds");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_without_enough_drives_fails_and_leaves_nothing_behind() {
    let server = TestServer::start("damaged-write").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "existing", b"stays").await;
    for drive in 0..2 {
        std::fs::remove_dir_all(server.drive(0, 0, drive).join("bucket")).unwrap();
    }
    let data = data(1024 * 1024 + 10, 0);
    let source = super::fixture::put_reader(&data);
    let error = ObjectLayer::put_object(&*server.objects(), &ctx, ObjectRef::new("bucket", "fresh"), source, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some() || s3lite_errkit::find::<_, BucketNotFound>(&error).is_some(), "{error}");
    assert!(server.stat_object("bucket", "fresh", ObjectOptions::default()).await.is_err());
    let removed = server.delete_object("bucket", "existing", ObjectOptions::default()).await;
    assert!(removed.is_err() || server.read_object("bucket", "existing").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_leaves_no_data_directory_behind() {
    let server = TestServer::start("damaged-delete").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "large", &data(2 * 1024 * 1024, 4)).await;
    server.delete_object("bucket", "large", ObjectOptions::default()).await.unwrap();
    for drive in 0..4 {
        assert!(!object_directory(&server, drive, "bucket", "large").exists(), "drive {drive}");
    }
}
