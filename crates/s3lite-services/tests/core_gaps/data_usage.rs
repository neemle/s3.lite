//! The data usage a node keeps: read from its file, from the backup of its file, and not read when the drives cannot say.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::{BucketUsageInfo, DataUsageInfo};
use std::collections::HashMap;

fn usage_of(buckets: &[(&str, BucketUsageInfo)]) -> Vec<u8> {
    let info = DataUsageInfo { buckets_usage: buckets.iter().map(|(name, usage)| (name.to_string(), usage.clone())).collect::<HashMap<_, _>>(), ..Default::default() };
    serde_json::to_vec(&info).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usage_is_read_from_its_file_and_from_the_backup_of_its_file_and_the_old_replication_numbers_find_no_target_without_a_config() {
    let server = TestServer::start("core-usage-files").await;
    let (api, token) = (server.objects(), tokio_util::sync::CancellationToken::new());
    let legacy = |apply: fn(&mut BucketUsageInfo)| {
        let mut usage = BucketUsageInfo { size: 10, ..Default::default() };
        apply(&mut usage);
        usage
    };
    let file = usage_of(&[
        ("sent", legacy(|usage| usage.replicated_size_v1 = 5)),
        ("failed", legacy(|usage| usage.replication_failed_count_v1 = 1)),
        ("lost", legacy(|usage| usage.replication_failed_size_v1 = 1)),
        ("waiting", legacy(|usage| usage.replication_pending_count_v1 = 1)),
        ("plain", legacy(|_| {})),
    ]);
    save_config(&Ctx::background(), &api, DATA_USAGE_OBJ_NAME_PATH, &file).await.unwrap();

    let info = load_data_usage_from_backend(&token, api.clone()).await.expect("the usage of the file");
    assert_eq!(info.buckets_usage.len(), 5);
    assert!(info.replication_info.is_empty(), "the buckets have no replication config to name a target");

    // only the backup is there: the file is gone
    delete_config(&Ctx::background(), &api, DATA_USAGE_OBJ_NAME_PATH).await.unwrap();
    save_config(&Ctx::background(), &api, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp"), &file).await.unwrap();
    let kept = read_data_usage_buffer(&Ctx::background(), &api).await.expect("the backup is read");
    assert!(kept.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_usage_that_the_drives_cannot_say_is_an_error_and_a_usage_nobody_wrote_is_empty() {
    let (server, faults) = TestServer::start_faulty("core-usage-faulty").await;
    let (api, token) = (server.objects(), tokio_util::sync::CancellationToken::new());
    assert!(load_data_usage_from_backend(&token, api.clone()).await.expect("nothing is written").buckets_usage.is_empty());

    for drive in 0..4 {
        faults.inject(Rule::failing(Op::ReadXl, drive));
        faults.inject(Rule::failing(Op::ReadVersion, drive));
    }
    assert!(load_data_usage_from_backend(&token, api).await.is_err());
}
