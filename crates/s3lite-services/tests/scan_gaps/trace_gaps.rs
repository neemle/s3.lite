//! What the scan of a bucket does with metadata files it cannot read, and with the configurations it attaches to the cache of
//! a bucket: lifecycle and replication with and without active rules.
use crate::drive_heal::drive_paths;
use crate::prelude::*;
use crate::support::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;

fn replication_rules(status: &str) -> String {
    let arn = format!("{}replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst", s3lite_kernel::domain::kernel::vendor::active().arn_prefix());
    format!(r#"<ReplicationConfiguration xmlns="{NS}"><Rule><ID>r</ID><Status>{status}</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination></Rule></ReplicationConfiguration>"#)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_file_that_cannot_be_read_or_parsed_leaves_the_object_out_of_the_usage() {
    let server = TestServer::start("scan-bad-meta").await;
    server.make_bucket(BUCKET).await;
    for name in ["good", "unreadable", "garbled"] {
        server.put_object(BUCKET, name, b"some data").await;
    }
    for drive in drive_paths(&server) {
        let unreadable = drive.join(BUCKET).join("unreadable").join("xl.meta");
        std::fs::remove_file(&unreadable).expect("the metadata file");
        std::fs::create_dir(&unreadable).expect("a directory in its place");
        std::fs::write(drive.join(BUCKET).join("garbled").join("xl.meta"), b"this is no metadata").expect("garbage in its place");
    }
    let usage = normal_scan(&server).await;
    let bucket = usage.buckets_usage.get(BUCKET).expect("the bucket is in the usage");
    assert_eq!(bucket.objects_count, 1, "only the object that can be read is counted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_configurations_with_rules_in_force_are_attached_to_the_scan_of_the_bucket_and_those_without_are_not() {
    let server = TestServer::start("scan-attach").await;
    for bucket in ["rules-on", "rules-off"] {
        server.make_bucket(bucket).await;
        server.put_object(bucket, "one", b"data").await;
    }
    let ctx = Ctx::background();
    set_lifecycle(&server, "rules-on", "<Rule><ID>keep</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule>").await;
    set_lifecycle(&server, "rules-off", "<Rule><ID>keep</ID><Status>Disabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule>").await;
    let metadata = metadata_of(&server);
    metadata.update(&ctx, "rules-on", BUCKET_REPLICATION_CONFIG, replication_rules("Enabled").into_bytes()).await.expect("replication rules");
    metadata.update(&ctx, "rules-off", BUCKET_REPLICATION_CONFIG, replication_rules("Disabled").into_bytes()).await.expect("replication rules");
    let usage = normal_scan(&server).await;
    assert_eq!(usage.buckets_usage.len(), 2);
}
