//! A node with one pool answers the operations on the copies of an object from its only pool; a prefix is deleted from
//! every pool, a delete that replication asks for lands where the object is, and a pool with a tiered version is
//! decommissioned with the tier information of the version.
use s3lite_services::cmd::PoolDecommissionControl;
use crate::fixture::{BUCKET, Cluster, V1, V2, delete_of};
use crate::warm::{TIER, register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, TransitionOptions};
use s3lite_services::admin_types::HealOpts;
use s3lite_services::cmd::RequestError;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn a_node_with_one_pool_changes_the_tags_the_metadata_and_the_tier_of_a_version_in_that_pool() {
    let cluster = Cluster::start("pg-single-pool-ops", 1).await;
    register_tier(&cluster);
    let written = cluster.put_version(0, "o", V1, 100).await;
    let ctx = Ctx::background();

    cluster.objects().put_object_tags(&ctx, ObjectRef::new(BUCKET, "o"), "color=blue", ObjectOptions::default()).await.expect("tags");
    let tags = cluster.objects().get_object_tags(&ctx, BUCKET, "o", ObjectOptions::default()).await.expect("tags").expect("some tags");
    assert_eq!(tags.string(), "color=blue");
    cluster.objects().put_object_metadata(&ctx, BUCKET, "o", ObjectOptions { version_id: V1.to_string(), m_time: written.mod_time, ..Default::default() }).await.expect("metadata");
    cluster.objects().check_abandoned_parts(&ctx, BUCKET, "o", HealOpts { remove: true, ..Default::default() }).await.expect("nothing is abandoned");

    let options = ObjectOptions {
        version_id: V1.to_string(),
        versioned: true,
        m_time: written.mod_time,
        transition: TransitionOptions { tier: TIER.to_string(), e_tag: written.e_tag.clone(), ..Default::default() },
        ..Default::default()
    };
    cluster.objects().transition_object(&ctx, BUCKET, "o", options).await.expect("transition");
    assert_eq!(cluster.get_in(0, "o", V1).await.expect("version").transitioned_object.status, "complete");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_of_a_node_with_one_pool_goes_to_that_pool() {
    let cluster = Cluster::start_unversioned("pg-single-pool-upload", 1).await;
    let ctx = Ctx::background();

    let upload = cluster.objects().new_multipart_upload(&ctx, BUCKET, "key", ObjectOptions::default()).await.expect("upload");

    assert!(!upload.upload_id.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prefix_is_deleted_from_every_pool_that_holds_objects_below_it() {
    let cluster = Cluster::start_unversioned("pg-delete-prefix", 2).await;
    cluster.put_null(0, "dir/a", 10).await;
    cluster.put_null(1, "dir/b", 10).await;
    cluster.put_null(0, "other", 10).await;

    cluster.delete("dir/", ObjectOptions { delete_prefix: true, ..Default::default() }).await.expect("the prefix is deleted");

    for object in ["dir/a", "dir/b"] {
        assert!(!cluster.has_entry(0, object) && !cluster.has_entry(1, object), "{object} is gone");
    }
    assert!(cluster.has_entry(0, "other"), "what is not below the prefix stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_an_object_that_a_marker_hides_answers_with_that_marker_and_adds_no_second_one() {
    let cluster = Cluster::start("pg-delete-marker-twice", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let options = || ObjectOptions { versioned: true, ..Default::default() };

    let first = cluster.delete("o", options()).await.expect("the marker");
    let second = cluster.delete("o", options()).await.expect("the delete of an object that a marker hides");

    assert!(!first.version_id.is_empty());
    assert_eq!(second.version_id, first.version_id, "the marker that is there answers");
    assert_eq!(second.name, "o");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_replication_asks_for_adds_its_marker_in_the_pool_that_holds_the_object() {
    let cluster = Cluster::start("pg-delete-replicated", 2).await;
    cluster.put_version(1, "o", V1, 200).await;

    let marker = cluster.delete("o", ObjectOptions { versioned: true, replication_request: true, ..Default::default() }).await.expect("the marker");

    assert!(!marker.version_id.is_empty());
    assert!(cluster.holds(1, "o", V1).await, "the version stays under its marker");
    assert!(cluster.get_in(1, "o", &marker.version_id).await.is_err(), "the marker is in the pool of the object");
    assert!(!cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_with_a_tiered_version_is_decommissioned_with_the_tier_information_of_the_version() {
    let cluster = Cluster::start("pg-decom-tiered", 2).await;
    register_tier(&cluster);
    let written = cluster.put_version(0, "cold", V1, 300).await;
    transition_in(&cluster, 0, "cold", &written).await;
    cluster.put_version(0, "hot", V1, 200).await;
    let ctx = Ctx::background();

    cluster.pools().decommission(&ctx, &[0]).await.expect("the decommission starts");
    let mut ended = None;
    for _ in 0..600 {
        if let Ok(status) = cluster.pools().status(&ctx, 0).await
            && let Some(info) = status.decommission
            && (info.complete || info.failed || info.canceled)
        {
            ended = Some(info);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let info = ended.expect("the decommission ends");
    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.has_entry(0, "cold") && !cluster.has_entry(0, "hot"));
    assert_eq!(cluster.get_in(1, "cold", V1).await.expect("the tiered version moved").transitioned_object.status, "complete", "it stays in the tier");
    assert!(cluster.holds(1, "hot", V1).await);
    assert!(cluster.delete("cold", delete_of(V1)).await.is_ok(), "the moved version is deleted like any other");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_needs_pools_to_decommission_and_a_node_with_more_than_one_pool() {
    let ctx = Ctx::background();
    let single = Cluster::start("pg-decom-single", 1).await;
    let refused = single.pools().decommission(&ctx, &[0]).await.expect_err("one pool");
    assert!(s3lite_errkit::find::<_, RequestError>(&refused).is_some(), "{refused:#}");

    let two = Cluster::start("pg-decom-none", 2).await;
    let refused = two.pools().decommission(&ctx, &[]).await.expect_err("no pool named");
    assert!(s3lite_errkit::find::<_, RequestError>(&refused).is_some(), "{refused:#}");
}
