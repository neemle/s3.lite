//! The healing of a bucket across two sites: a lock the peer must get, the purge of a deleted bucket, and a peer that refuses.
use crate::fixture::{Linked, linked, make_bucket};
use crate::heal_support::{has_bucket, heal_until};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_services::cmd::{SrDeps, get_sr_bucket_delete_op, update_local_bucket_cors_metadata};
use s3lite_testkit::site_pair::SiteNode;
use tonic::Status;

const CORS: &[u8] = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

/// Whether the site remembers the bucket as deleted (the marker the sites purge together).
async fn remembers_deletion(site: &SiteNode, bucket: &str) -> bool {
    let options = BucketOptions { deleted: true, ..Default::default() };
    site.server.objects().list_buckets(&Ctx::background(), options).await.is_ok_and(|buckets| buckets.iter().any(|info| info.name == bucket && !info.deleted.is_zero()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_with_object_lock_is_made_on_the_peer_with_the_lock() {
    let Linked { first, second, .. } = linked("gaps-lock").await;
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    first.server.objects().make_bucket(&Ctx::background(), "vault", options).await.unwrap();
    heal_until(&first, "the bucket with the lock on the peer", || has_bucket(&second, "vault")).await;
    let (config, _) = second.server.app.buckets.bucket_metadata_sys.get_object_lock_config("vault").await.expect("the lock of the bucket");
    assert!(config.enabled(), "the peer has the lock");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_deleted_bucket_is_purged_on_both_sites_once_both_have_deleted_it() {
    let Linked { first, second, .. } = linked("gaps-purge").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let options = DeleteBucketOptions { sr_delete_op: get_sr_bucket_delete_op(true), ..Default::default() };
    first.server.objects().delete_bucket(&Ctx::background(), "photos", options).await.unwrap();
    heal_until(&first, "the bucket gone from the peer", || async { !has_bucket(&second, "photos").await }).await;
    heal_until(&first, "the deleted markers purged", || async { !remembers_deletion(&first, "photos").await && !remembers_deletion(&second, "photos").await }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_removal_of_a_bucket_keeps_it_until_it_answers() {
    let Linked { first, second, .. } = linked("gaps-refuse-delete").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let options = DeleteBucketOptions { sr_delete_op: get_sr_bucket_delete_op(true), ..Default::default() };
    first.server.objects().delete_bucket(&Ctx::background(), "photos", options).await.unwrap();
    second.faults.fail("bucket_op", Status::unavailable("busy"));
    heal_until(&first, "the peer was asked to delete", || async { second.faults.count("bucket_op") > 0 }).await;
    assert!(has_bucket(&second, "photos").await, "the peer refused");
    second.faults.heal();
    heal_until(&first, "the bucket gone from the peer", || async { !has_bucket(&second, "photos").await }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_cors_of_a_bucket_is_asked_again() {
    let Linked { first, second, .. } = linked("gaps-refuse-cors").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    update_local_bucket_cors_metadata(SrDeps::of(first.server.app), &first.server.objects(), "photos", Some(CORS.to_vec())).await.unwrap();
    second.faults.fail("replicate_bucket_meta", Status::unavailable("busy"));
    heal_until(&first, "the peer was asked for the CORS", || async { second.faults.count("replicate_bucket_meta") > 0 }).await;
    assert!(!has_cors(&second).await, "the peer refused");
    second.faults.heal();
    heal_until(&first, "the CORS on the peer", || has_cors(&second)).await;
}

async fn has_cors(site: &SiteNode) -> bool {
    site.server.app.buckets.bucket_metadata_sys.get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| !xml.is_empty())
}
