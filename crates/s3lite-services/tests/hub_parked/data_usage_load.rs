//! The data usage the scanner stored: loaded from its file or from its backup, with the old forms of the file filled in, and
//! stored with a backup on every tenth update.
use anyhow::anyhow;
use s3lite_types::cmd::data_usage_utils::{BucketUsageInfo, DataUsageInfo};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_scanner::data_usage::store_data_usage_in_backend;
use s3lite_service_core::cmd::{DATA_USAGE_OBJ_NAME_PATH, load_data_usage_from_backend, read_config, save_config};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::repl_bed::{Replication, SOURCE};
use s3lite_notify::internal::event::target;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

async fn load(bed: &Replication) -> anyhow::Result<DataUsageInfo> {
    load_data_usage_from_backend(&CancellationToken::new(), bed.objects()).await
}

async fn store(bed: &Replication, path: &str, info: &DataUsageInfo) {
    save_config(&Ctx::background(), &bed.objects(), path, &serde_json::to_vec(info).expect("json")).await.expect("the file is stored");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_data_usage_is_loaded_from_its_file_or_its_backup_and_the_old_forms_of_the_file_are_filled_in() {
    let bed = Replication::start("data-usage-load").await;
    assert!(load(&bed).await.expect("nothing stored").buckets_usage.is_empty(), "no file, no backup: nothing is known");

    // the backup alone: an old file knew the sizes of the buckets only
    let backup = DataUsageInfo { bucket_sizes: HashMap::from([(SOURCE.to_string(), 42)]), ..Default::default() };
    store(&bed, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp"), &backup).await;
    let loaded = load(&bed).await.expect("the backup");
    assert_eq!(loaded.buckets_usage[SOURCE].size, 42, "the usage of the bucket is made of its size");

    // the file wins; a file that has the usage of the buckets only gets their sizes, and the numbers of the replication
    // of an old file go to the target of the configuration of the bucket
    let legacy = BucketUsageInfo { size: 10, replicated_size_v1: 7, replication_failed_count_v1: 1, ..Default::default() };
    let usage = HashMap::from([(SOURCE.to_string(), legacy.clone()), ("plain".to_string(), legacy), ("quiet".to_string(), BucketUsageInfo { size: 3, ..Default::default() })]);
    store(&bed, DATA_USAGE_OBJ_NAME_PATH, &DataUsageInfo { buckets_usage: usage, ..Default::default() }).await;
    let loaded = load(&bed).await.expect("the file");
    assert_eq!(loaded.bucket_sizes[SOURCE], 10);
    assert_eq!(loaded.bucket_sizes["quiet"], 3);
    assert_eq!(loaded.replication_info.len(), 1, "a bucket without a configuration has no target: {:?}", loaded.replication_info.keys());
    let target = &loaded.replication_info[&bed.arn];
    assert_eq!((target.replicated_size, target.replication_failed_count), (7, 1));

    // a file that is not JSON is an error, not an empty usage
    save_config(&Ctx::background(), &bed.objects(), DATA_USAGE_OBJ_NAME_PATH, b"not json").await.expect("stored");
    assert!(load(&bed).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_data_usage_is_stored_as_it_comes_with_a_backup_on_every_tenth_update() {
    let bed = Replication::start("data-usage-store").await;
    let (sender, receiver) = tokio::sync::mpsc::channel(32);
    let (token, objects) = (CancellationToken::new(), bed.objects());
    let storing = tokio::spawn(async move { store_data_usage_in_backend(&token, objects, receiver).await });
    for count in 1..=12u64 {
        sender.send(DataUsageInfo { objects_total_count: count, ..Default::default() }).await.expect("the update is taken");
    }
    drop(sender);
    storing.await.expect("the storing ends with its channel");

    assert_eq!(load(&bed).await.expect("the file").objects_total_count, 12, "the last update is the file");
    let backup = read_config(&Ctx::background(), &bed.objects(), &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp")).await.expect("a backup was stored");
    let backup: DataUsageInfo = serde_json::from_slice(&backup).expect("json");
    assert!(backup.objects_total_count >= 10 && backup.objects_total_count < 12, "the backup is one of the later updates: {}", backup.objects_total_count);
}
