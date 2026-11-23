//! Damaged drives: format healing, healing an object, dangling objects that cannot be read any more.
use super::fixture::TestServer;
use s3lite_services::admin_types;
use anyhow::Result;
use s3lite_config::internal::config::drive;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::is_err_object_not_found;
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

fn object_directory(server: &TestServer, drive: usize, bucket: &str, object: &str) -> PathBuf {
    server.drive(0, 0, drive).join(bucket).join(object)
}

fn data(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 % 251) as u8).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_missing_on_a_drive_is_healed_back_and_stays_readable_meanwhile() {
    let server = TestServer::start("heal-object").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    for (name, size) in [("small", 100usize), ("large", 3 * 1024 * 1024)] {
        server.put_object("bucket", name, &data(size)).await;
        std::fs::remove_dir_all(object_directory(&server, 1, "bucket", name)).unwrap();
        assert_eq!(server.read_object("bucket", name).await.unwrap(), data(size), "one drive less is no problem");

        let (dry, error) = server.objects().heal_object(&ctx, ObjectRef::new("bucket", name), "", admin_types::HealOpts { dry_run: true, ..Default::default() }).await;
        assert!(error.is_none(), "{error:?}");
        assert_eq!(dry.object_size as usize, size);
        assert!(!object_directory(&server, 1, "bucket", name).exists(), "a dry run changes nothing");

        let (healed, error) = server.objects().heal_object(&ctx, ObjectRef::new("bucket", name), "", admin_types::HealOpts::default()).await;
        assert!(error.is_none(), "{error:?}");
        assert!(object_directory(&server, 1, "bucket", name).join("xl.meta").exists(), "{name} is back on the drive");
        assert_eq!(healed.after.drives.len(), 4);
        assert!(healed.after.drives.iter().all(|drive| drive.state == admin_types::DRIVE_STATE_OK));
    }
    let (_, error) = server.objects().heal_object(&ctx, ObjectRef::new("bucket", "never-written"), "", admin_types::HealOpts::default()).await;
    assert!(error.is_some_and(|error| is_err_object_not_found(&error)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_survives_on_too_few_drives_is_dangling_and_removed_when_healing_may_remove_it() {
    let server = TestServer::start("heal-dangling").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "orphan", &data(2048)).await;
    server.put_object("bucket", "kept", &data(2048)).await;
    for drive in 1..4 {
        std::fs::remove_dir_all(object_directory(&server, drive, "bucket", "orphan")).unwrap();
    }
    assert!(server.stat_object("bucket", "orphan", ObjectOptions::default()).await.is_err(), "one of four drives is no read quorum");

    let (_, error) = server.objects().heal_object(&ctx, ObjectRef::new("bucket", "orphan"), "", admin_types::HealOpts { remove: true, ..Default::default() }).await;
    assert!(error.is_some_and(|error| is_err_object_not_found(&error)) || !object_directory(&server, 0, "bucket", "orphan").exists());
    assert!(!object_directory(&server, 0, "bucket", "orphan").exists(), "the dangling remains are removed");
    assert_eq!(server.read_object("bucket", "kept").await.unwrap(), data(2048));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_without_its_format_file_gets_it_back_by_healing_the_format() {
    let server = TestServer::start("heal-format").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", &data(500)).await;
    let meta = server.pools().sys().meta().to_string();
    let format_file = server.drive(0, 0, 2).join(&meta).join("format.json");
    assert!(format_file.exists());
    std::fs::remove_file(&format_file).unwrap();

    let dry = server.objects().heal_format(&ctx, true).await.unwrap();
    assert_eq!(dry.disk_count, 4);
    assert!(!format_file.exists(), "a dry run does not write");
    let healed = server.objects().heal_format(&ctx, false).await.unwrap();
    assert_eq!(healed.disk_count, 4);
    assert!(format_file.exists(), "the format of the drive is written again");
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), data(500));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_missing_on_a_drive_is_healed_and_an_object_with_a_corrupt_shard_is_healed_by_a_deep_scan() {
    let server = TestServer::start("heal-bucket").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", &data(3 * 1024 * 1024)).await;
    std::fs::remove_dir_all(server.drive(0, 0, 3).join("bucket")).unwrap();
    let healed = server.objects().heal_bucket(&ctx, "bucket", admin_types::HealOpts::default()).await.unwrap();
    assert_eq!(healed.bucket, "bucket");
    assert!(server.drive(0, 0, 3).join("bucket").is_dir());

    // a part file that was damaged on one drive is found by a deep scan only
    let part_file = std::fs::read_dir(object_directory(&server, 0, "bucket", "key")).unwrap().filter_map(Result::ok).find(|entry| entry.path().is_dir()).map(|directory| directory.path().join("part.1")).unwrap();
    let mut damaged = std::fs::read(&part_file).unwrap();
    for byte in damaged.iter_mut().take(4096) {
        *byte ^= 0xFF;
    }
    std::fs::write(&part_file, damaged).unwrap();
    let (result, error) = server.objects().heal_object(&ctx, ObjectRef::new("bucket", "key"), "", admin_types::HealOpts { scan_mode: admin_types::HEAL_DEEP_SCAN, ..Default::default() }).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.object_size, 3 * 1024 * 1024);
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), data(3 * 1024 * 1024));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_empty_drive_is_formatted_and_healed_with_all_its_objects() {
    let server = TestServer::start("heal-replaced").await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "plain", MakeBucketOptions::default()).await.unwrap();
    server.objects().make_bucket(&ctx, "versioned", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    for index in 0..6 {
        server.put_object("plain", &format!("object-{index}"), &data(100 + index * 40_000)).await;
    }
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    for round in 0..2 {
        server.put_object_with("versioned", "key", &data(500 + round), versioned()).await;
    }
    server.put_object_with("versioned", "dir/", b"", versioned()).await;

    // the drive is replaced by an empty one
    let drive = server.drive(0, 0, 1).clone();
    for entry in std::fs::read_dir(&drive).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { std::fs::remove_dir_all(path).unwrap() } else { std::fs::remove_file(path).unwrap() }
    }
    let meta = server.pools().sys().meta().to_string();
    for index in 0..6 {
        assert_eq!(server.read_object("plain", &format!("object-{index}")).await.unwrap(), data(100 + index * 40_000), "readable while the drive is empty");
    }

    let healed = |bucket: &str, object: &str| drive.join(bucket).join(object).join("xl.meta").exists();
    for _ in 0..240 {
        if drive.join(&meta).join("format.json").exists() && (0..6).all(|index| healed("plain", &format!("object-{index}"))) && healed("versioned", "key") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(drive.join(&meta).join("format.json").exists(), "the drive was formatted again");
    for index in 0..6 {
        assert!(healed("plain", &format!("object-{index}")), "object-{index} was healed onto the new drive");
    }
    assert!(healed("versioned", "key"));
}
