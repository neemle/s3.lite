//! Restores that meet other writers: a replaced or deleted version, a takeover by a later POST, a direct caller, versions.
use crate::fixture::{BUCKET, Node, payload};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use s3lite_types::cmd::{InvalidObjectState, ObjectNotFound, RestoreError, VersionNotFound};
use std::sync::Arc;

/// Makes the next download of the tier run `action` first.
fn at_next_download<Action>(node: &Node, action: Action)
where
    Action: Fn(Arc<dyn ObjectLayer>) -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static,
{
    let objects = node.objects();
    *node.tier.on_get.lock() = Some(Arc::new(move || action(objects.clone())));
}

fn replace_object(name: &'static str) -> impl Fn(Arc<dyn ObjectLayer>) -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static {
    move |objects| {
        Box::pin(async move {
            let source = s3lite_testkit::services_server::reader_of(b"replacement");
            objects.put_object(&Ctx::background(), s3lite_ports::cmd::ObjectRef::new(BUCKET, name), source, ObjectOptions::default()).await.expect("replace");
        })
    }
}

fn remove_object(name: &'static str) -> impl Fn(Arc<dyn ObjectLayer>) -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static {
    move |objects| {
        Box::pin(async move {
            objects.delete_object(&Ctx::background(), BUCKET, name, ObjectOptions::default()).await.expect("delete");
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_whose_version_was_replaced_meanwhile_restores_nothing() {
    let node = Node::start("races-replaced").await;
    node.transitioned("o", &payload(70_000)).await;
    at_next_download(&node, replace_object("o"));
    let error = node.restore("o", 1).await.expect_err("the version is gone");
    assert!(has(&error, &RestoreError::RestoreSuperseded), "{error:#}");
    assert_eq!(node.read_all("o").await, b"replacement");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_of_a_version_that_changed_is_refused() {
    let node = Node::start("races-direct-replaced").await;
    node.transitioned("o", &payload(70_000)).await;
    at_next_download(&node, replace_object("o"));
    let error = node.restore_directly("o", "", 1).await.expect_err("the content changed");
    assert!(find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
    assert_eq!(node.read_all("o").await, b"replacement");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_deleted_while_it_is_downloaded_cannot_be_restored() {
    let node = Node::start("races-deleted").await;
    node.transitioned("o", &payload(70_000)).await;
    at_next_download(&node, remove_object("o"));
    let error = node.restore("o", 1).await.expect_err("deleted");
    assert!(find::<_, VersionNotFound>(&error).is_some() || find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_of_a_version_deleted_meanwhile_reports_it_missing() {
    let node = Node::start("races-direct-deleted").await;
    node.transitioned("o", &payload(70_000)).await;
    at_next_download(&node, remove_object("o"));
    let error = node.restore_directly("o", "", 1).await.expect_err("deleted");
    assert!(find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_post_takes_over_the_marker_of_a_restore_that_is_not_running() {
    let node = Node::start("races-takeover").await;
    let data = payload(70_000);
    node.transitioned("o", &data).await;
    let (first, first_posted) = node.post("o", 1).await.expect("first post");
    first.owner.as_ref().expect("owner").release();
    let (second, second_posted) = node.post("o", 2).await.expect("second post takes the marker over");
    let error = node.rehydrate("o", &first, &first_posted).await.expect_err("superseded");
    assert!(has(&error, &RestoreError::RestoreSuperseded), "{error:#}");
    assert!(node.info("o").await.restore_ongoing, "the first attempt left the marker of the second alone");
    node.rehydrate("o", &second, &second_posted).await.expect("the second attempt restores");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_caller_restores_the_latest_version_without_a_post() {
    let node = Node::start("races-direct").await;
    let data = payload(70_000);
    node.transitioned("o", &data).await;
    node.restore_directly("o", "", 1).await.expect("restore");
    assert!(!node.info("o").await.restore_ongoing);
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_does_not_exist_cannot_be_restored_directly() {
    let node = Node::start("races-direct-missing").await;
    let error = node.restore_directly("nothing", "", 1).await.expect_err("missing");
    assert!(find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
    let error = node.restore_directly("nothing", "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23", 1).await.expect_err("missing version");
    assert!(find::<_, VersionNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hot_version_cannot_be_restored_directly() {
    let node = Node::start("races-direct-hot").await;
    node.server.put_object(BUCKET, "hot", b"data").await;
    let error = node.restore_directly("hot", "", 1).await.expect_err("not transitioned");
    assert!(find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_version_is_restored_by_its_id_while_the_latest_stays_hot() {
    let node = Node::start_versioned("races-versions").await;
    let old = payload(70_000);
    let written = node.server.put_object_with(BUCKET, "o", &old, ObjectOptions { versioned: true, ..Default::default() }).await;
    let transitioned = node.move_to_tier("o", &written).await;
    let latest = node.server.put_object_with(BUCKET, "o", b"newer", ObjectOptions { versioned: true, ..Default::default() }).await;
    node.restore_directly("o", &transitioned.version_id, 1).await.expect("restore of the old version");
    let restored = node.info_of("o", &transitioned.version_id).await;
    assert!(!restored.restore_ongoing && restored.restore_expires.unix_nanos() > 0);
    assert_eq!(node.info("o").await.version_id, latest.version_id);
    let (status, posted) = node.post_version("o", &transitioned.version_id, 3).await.expect("renewal of the restored copy");
    assert!(status.attempt.is_none());
    assert!(posted.version_id == transitioned.version_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_marker_on_top_cannot_be_restored_without_naming_the_version_below() {
    let node = Node::start_versioned("races-marker").await;
    node.transitioned("o", &payload(70_000)).await;
    let deleted = ObjectOptions { versioned: true, ..Default::default() };
    node.objects().delete_object(&Ctx::background(), BUCKET, "o", deleted).await.expect("delete marker");
    let error = node.restore_directly("o", "", 1).await.expect_err("the latest is a delete marker");
    assert!(error.to_string().to_lowercase().contains("not allowed") || find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}
