//! Buckets made and deleted on one site, and the bucket operations a site asks of its peer.
use crate::fixture::{Linked, delete_bucket, linked, make_bucket, rpc, system};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;

async fn has_bucket(site: &SiteNode, bucket: &str) -> bool {
    site.server.objects().get_bucket_info(&Ctx::background(), bucket, BucketOptions::default()).await.is_ok()
}

async fn rule_ids(site: &SiteNode, bucket: &str) -> Vec<String> {
    let (config, _) = site.server.app.buckets.bucket_metadata_sys.get_replication_config(&Ctx::background(), bucket).await.unwrap();
    config.rules.iter().map(|rule| rule.id.clone()).collect()
}

fn operation(bucket: &str, operation: &str) -> pb::BucketOpRequest {
    pb::BucketOpRequest { bucket: bucket.to_string(), operation: operation.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_made_on_one_site_exists_on_the_other_with_versioning_and_replication_rules() {
    let Linked { first, second, .. } = linked("bucket-make").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    assert!(has_bucket(&second, "photos").await);
    let (versioning, _) = second.server.app.buckets.bucket_metadata_sys.get_versioning_config("photos").await.unwrap();
    assert!(versioning.unwrap().enabled());
    let first_rules = rule_ids(&first, "photos").await;
    assert_eq!(first_rules, [format!("site-repl-{}", second.server.app.cells.rt.deployment_id())]);
    assert_eq!(rule_ids(&second, "photos").await, [format!("site-repl-{}", first.server.app.cells.rt.deployment_id())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_with_object_lock_keeps_the_lock_on_the_other_site() {
    let Linked { first, second, .. } = linked("bucket-lock").await;
    make_bucket(&first, "vault", MakeBucketOptions { lock_enabled: true, ..Default::default() }).await.unwrap();
    let (lock, _) = second.server.app.buckets.bucket_metadata_sys.get_object_lock_config("vault").await.unwrap();
    assert!(lock.enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn making_a_bucket_again_changes_nothing_on_the_peer() {
    let Linked { first, second, .. } = linked("bucket-again").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let again = system(&first).make_bucket_hook("photos", MakeBucketOptions::default()).await;
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(rule_ids(&second, "photos").await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_deleted_on_one_site_is_deleted_on_the_other() {
    let Linked { first, second, .. } = linked("bucket-delete").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    delete_bucket(&first, "photos").await;
    system(&first).delete_bucket_hook("photos", false).await.unwrap();
    assert!(!has_bucket(&second, "photos").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_is_down_fails_the_bucket_hook_and_the_bucket_stays_local() {
    let Linked { first, second, .. } = linked("bucket-down").await;
    second.go_down();
    let error = make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("site-b"), "{error}");
    assert!(has_bucket(&first, "photos").await && !has_bucket(&second, "photos").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_a_bucket_operation_is_named_in_the_error() {
    let Linked { first, second, .. } = linked("bucket-refused").await;
    second.faults.fail("bucket_op", tonic::Status::unavailable("busy"));
    let error = make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_runs_the_bucket_operations_a_site_asks_for() {
    let Linked { second, .. } = linked("bucket-ops").await;
    let client = rpc(&second);
    let make = pb::BucketOpRequest { versioning_enabled: true, ..operation("tapes", "make-with-versioning") };
    client.clone().bucket_op(make).await.unwrap();
    assert!(has_bucket(&second, "tapes").await);
    assert!(client.clone().bucket_op(operation("tapes", "force-delete-bucket")).await.is_err(), "a force delete is refused");
    assert!(client.clone().bucket_op(operation("tapes", "delete-bucket")).await.is_err(), "a delete that only names the bucket is refused");
    assert!(has_bucket(&second, "tapes").await, "the bucket is kept");
    second.server.objects().delete_bucket(&Ctx::background(), "tapes", DeleteBucketOptions::default()).await.unwrap();
    client.clone().bucket_op(operation("tapes", "purge-deleted-bucket")).await.unwrap();
    let refused = client.clone().bucket_op(operation("tapes", "no-such-operation")).await.unwrap_err();
    assert_eq!(refused.code(), tonic::Code::InvalidArgument);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_create_does_not_bring_back_a_deleted_bucket() {
    let Linked { first, second, .. } = linked("bucket-stale").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    delete_bucket(&first, "photos").await;
    system(&first).delete_bucket_hook("photos", false).await.unwrap();
    let stale = pb::BucketOpRequest {
        created_at: Some(pb::Time { seconds: 1_000, nanos: 0 }),
        versioning_enabled: true,
        ..operation("photos", "make-with-versioning")
    };
    assert!(rpc(&second).bucket_op(stale).await.is_err());
    assert!(!has_bucket(&second, "photos").await);
}
