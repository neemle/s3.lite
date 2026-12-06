//! The bucket metadata system where the storage or the bucket is not what it should be: a bucket that is not there, a lock that
//! is refused, metadata that is stale or corrupt, a KMS that fails, a usage that times out.
use crate::common::*;
use crate::prelude::*;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::kms_faults::{KmsFaults, faulty_kms};
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;

/// A replication document that names a target by its ARN (the name of the product is assembled so that this file does not hold it).
fn replication_document() -> String {
    let arn = format!("{}replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst", s3lite_kernel::domain::kernel::vendor::active().arn_prefix());
    format!(r#"<ReplicationConfiguration xmlns="{}"><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination></Rule></ReplicationConfiguration>"#, crate::common::S3_NAMESPACE)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_configuration_of_a_bucket_whose_metadata_cannot_be_loaded_cannot_be_read() {
    let server = server_with_bucket("bms-nobucket").await;
    let sys = metadata_sys(&server);
    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    sys.remove_entries(&[BUCKET.to_string()]);
    assert!(sys.get_tagging_config(BUCKET).await.is_err());
    assert!(sys.get_sse_config(BUCKET).await.is_err());
    assert!(sys.get_replication_config(&ctx(), BUCKET).await.is_err());
    assert!(sys.get_bucket_targets_config(BUCKET).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_configuration_read_from_the_disk_after_the_memory_lost_it_is_handed_to_the_replication() {
    let server = server_with_bucket("bms-reloaded").await;
    let sys = metadata_sys(&server);
    sys.update(&ctx(), BUCKET, BUCKET_REPLICATION_CONFIG, replication_document().into_bytes()).await.expect("the replication document is kept as it is");
    sys.remove_entries(&[BUCKET.to_string()]);
    sys.get_replication_config(&ctx(), BUCKET).await.expect("the document is read again");
    sys.remove_entries(&[BUCKET.to_string()]);
    sys.get_bucket_targets_config(BUCKET).await.expect("the targets are read again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_waits_for_no_lock_that_is_refused() {
    let server = server_with_bucket("bms-locks").await;
    let sys = metadata_sys(&server);
    FaultyObjects::install(server.app).refuse_locks();
    assert!(sys.update(&ctx(), BUCKET, BUCKET_TAGGING_CONFIG, tagging_document().into_bytes()).await.is_err());
    assert!(sys.update_expiry_lc_config(&ctx(), BUCKET, None, Timestamp::now()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lifecycle_of_a_bucket_whose_document_is_corrupt_cannot_be_deleted() {
    let server = server_with_bucket("bms-corrupt-lifecycle").await;
    let sys = metadata_sys(&server);
    let mut metadata = sys.get_config_from_disk(&ctx(), BUCKET).await.expect("the metadata");
    metadata.lifecycle_config_xml = b"<LifecycleConfiguration>".to_vec();
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&metadata)).await;
    sys.remove_entries(&[BUCKET.to_string()]);
    assert!(sys.delete(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_targets_are_not_kept_when_the_kms_cannot_seal_them() {
    let server = TestServer::start("bms-kms").await;
    server.make_bucket(BUCKET).await;
    let (kms, faults) = faulty_kms("bms-test-key").expect("the faulty KMS");
    *server.app.cells.cfg.kms.write() = Some(kms);
    let sys = metadata_sys(&server);
    KmsFaults::set(&faults.generate_key, true);
    let failure = sys.update(&ctx(), BUCKET, BUCKET_TARGETS_FILE, br#"{"Targets":[]}"#.to_vec()).await.failure();
    assert!(failure.to_string().contains("Error encrypting bucket target metadata"), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_refresh_keeps_the_memory_that_is_not_older_than_the_disk() {
    let server = server_with_bucket("bms-refresh").await;
    let sys = metadata_sys(&server);
    let objects = server.objects();
    sys.refresh_bucket(&ctx(), &objects, BUCKET).await;
    sys.refresh_bucket(&ctx(), &objects, BUCKET).await;
    assert!(sys.get_value(BUCKET).1.is_ok());
}

#[test]
fn an_encryption_configuration_with_other_than_one_rule_is_not_supported() {
    let one = sse_document();
    assert!(validate_bucket_sse_config(&mut one.as_bytes()).is_ok());
    let two = one.replace("</Rule>", "</Rule><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule>");
    let refused = validate_bucket_sse_config(&mut two.as_bytes());
    assert!(refused.is_err(), "{refused:?}");
}

fn quota_system(server: &TestServer) -> BucketQuotaSys {
    new_bucket_quota_sys_over(&server.app.buckets.bucket_metadata_sys, s3lite_services::internal::cachevalue::new::<DataUsageInfo>(), &server.app.infra)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_quota_of_a_bucket_whose_metadata_cannot_be_loaded_is_unknown() {
    let server = server_with_bucket("bms-quota-corrupt").await;
    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    metadata_sys(&server).remove_entries(&[BUCKET.to_string()]);
    let sys = quota_system(&server);
    assert!(sys.get_value(&ctx(), BUCKET).await.is_err());
    assert!(sys.enforce_quota_hard(&ctx(), BUCKET, 10).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_usage_that_timed_out_is_not_reported_as_unreliable() {
    let server = server_with_bucket("bms-quota-timeout").await;
    let objects = FaultyObjects::install(server.app);
    objects.fail_with("get_object_n_info", || OperationTimedOut::default().into());
    let sys = quota_system(&server);
    sys.initialize(Some(server.objects()));
    assert_eq!(sys.get_bucket_usage_info(&ctx(), BUCKET).await.size, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versioning_of_a_bucket_whose_metadata_cannot_be_loaded_is_fatal_in_every_question() {
    let server = server_with_bucket("bms-versioning-corrupt").await;
    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    metadata_sys(&server).remove_entries(&[BUCKET.to_string()]);
    let versioning = std::sync::Arc::new(new_bucket_versioning_sys_over(&server.app.buckets.bucket_metadata_sys, server.app.host_ports()));
    let asks: [(&str, std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>); 4] = {
        let (first, second, third, fourth) = (versioning.clone(), versioning.clone(), versioning.clone(), versioning.clone());
        [
            ("enabled", Box::pin(async move { first.enabled(BUCKET).await })),
            ("prefix_enabled", Box::pin(async move { second.prefix_enabled(BUCKET, "p/").await })),
            ("suspended", Box::pin(async move { third.suspended(BUCKET).await })),
            ("prefix_suspended", Box::pin(async move { fourth.prefix_suspended(BUCKET, "p/").await })),
        ]
    };
    for (name, ask) in asks {
        assert!(tokio::spawn(ask).await.is_err(), "{name} panics");
    }
}
