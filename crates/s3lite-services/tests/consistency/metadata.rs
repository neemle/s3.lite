//! A metadata change of an object whose copies live in several pools: one evaluation over the merged copies, the same
//! result in every copy.
use crate::fixture::{BUCKET, Cluster, V1, V2, compliance_lock};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLockState, ObjectOptions, eval_metadata_fn_sync};
use s3lite_services::cmd::replace_object_lock_metadata;
use s3lite_types::cmd::{MethodNotAllowed, ObjectInfo, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::replication::{ReplicateDecision, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const OLD_STAMP: &str = "2024-01-01T00:00:00.000000001Z";
const NEW_STAMP: &str = "2024-01-01T00:00:00.000000002Z";

fn tagging_stamp_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")
}

fn meta(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

/// The options of a metadata change of one version that runs `change` once over the merged copies.
fn change_of(version_id: &str, m_time: s3lite_time::Timestamp, change: impl Fn(&mut ObjectInfo) + Send + Sync + 'static) -> (ObjectOptions, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    let callback = eval_metadata_fn_sync(move |info: &mut ObjectInfo, _failure| {
        counter.fetch_add(1, Ordering::SeqCst);
        change(info);
        (ReplicateDecision::default(), None)
    });
    (ObjectOptions { version_id: version_id.to_string(), m_time, eval_metadata_fn: Some(callback), ..Default::default() }, runs)
}

async fn update(cluster: &Cluster, object: &str, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
    cluster.objects().put_object_metadata(&Ctx::background(), BUCKET, object, options).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_change_is_evaluated_once_and_reaches_every_copy_of_the_version() {
    let cluster = Cluster::start("cons-meta-copies", 2).await;
    let older = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("x-amz-meta-old", "1"), ("x-amz-meta-keep", "same")]), ..Cluster::version_options(V1, 300) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: meta(&[("x-amz-meta-old", "1"), ("x-amz-meta-keep", "same")]), ..Cluster::version_options(V1, 100) }).await;
    let (options, runs) = change_of(V1, older.mod_time, |info| {
        info.user_defined.insert("x-amz-meta-color".to_string(), "blue".to_string());
        info.user_defined.remove("x-amz-meta-old");
    });

    let updated = update(&cluster, "o", options).await.expect("the change");

    assert_eq!(runs.load(Ordering::SeqCst), 1, "once, not once per pool");
    assert_eq!(updated.version_id, V1);
    for pool in 0..2 {
        let info = cluster.get_in(pool, "o", V1).await.expect("copy");
        assert_eq!(info.user_defined.get("x-amz-meta-color").map(String::as_str), Some("blue"), "pool {pool}");
        assert!(info.user_defined.get("x-amz-meta-old").is_none_or(String::is_empty), "pool {pool}: the removed key is gone");
        assert_eq!(info.user_defined.get("x-amz-meta-keep").map(String::as_str), Some("same"), "pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unqualified_metadata_change_goes_to_the_latest_version_only() {
    let cluster = Cluster::start("cons-meta-latest", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    let latest = cluster.put_version(1, "o", V2, 100).await;
    let (options, _) = change_of("", latest.mod_time, |info| {
        info.user_defined.insert("x-amz-meta-color".to_string(), "blue".to_string());
    });

    let updated = update(&cluster, "o", options).await.expect("the change");

    assert_eq!(updated.version_id, V2);
    let changed = cluster.get_in(1, "o", V2).await.expect("latest");
    assert_eq!(changed.user_defined.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    let untouched = cluster.get_in(0, "o", V1).await.expect("older");
    assert!(!untouched.user_defined.contains_key("x-amz-meta-color"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_change_of_a_delete_marker_is_refused() {
    let cluster = Cluster::start("cons-meta-marker", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let marker = cluster.marker_in(1, "o", 100).await;

    for version_id in ["", marker.version_id.as_str()] {
        let (options, runs) = change_of(version_id, marker.mod_time, |_| {});
        let error = update(&cluster, "o", options).await.expect_err("a marker has no metadata to change");
        assert!(s3lite_errkit::find::<_, MethodNotAllowed>(&error).is_some(), "{error:#}");
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_change_of_an_absent_object_is_not_found() {
    let cluster = Cluster::start("cons-meta-absent", 2).await;
    let (options, _) = change_of("", s3lite_time::Timestamp::now(), |_| {});
    let error = update(&cluster, "absent", options).await.expect_err("no such object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_of_the_callback_changes_no_copy() {
    let cluster = Cluster::start("cons-meta-error", 2).await;
    let older = cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let callback = eval_metadata_fn_sync(|info: &mut ObjectInfo, _failure| {
        info.user_defined.insert("x-amz-meta-color".to_string(), "blue".to_string());
        (ReplicateDecision::default(), Some(anyhow::anyhow!("not allowed")))
    });
    let options = ObjectOptions { version_id: V1.to_string(), m_time: older.mod_time, eval_metadata_fn: Some(callback), ..Default::default() };

    let error = update(&cluster, "o", options).await.expect_err("the callback refuses");

    assert!(error.to_string().contains("not allowed"), "{error:#}");
    for pool in 0..2 {
        assert!(!cluster.get_in(pool, "o", V1).await.expect("copy").user_defined.contains_key("x-amz-meta-color"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_without_a_callback_keeps_the_metadata_and_the_tags_of_the_copies() {
    let cluster = Cluster::start("cons-meta-no-callback", 2).await;
    let older = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1"), ("x-amz-meta-keep", "same")]), ..Cluster::version_options(V1, 300) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1"), ("x-amz-meta-keep", "same")]), ..Cluster::version_options(V1, 100) }).await;

    update(&cluster, "o", ObjectOptions { version_id: V1.to_string(), m_time: older.mod_time, ..Default::default() }).await.expect("the change");

    for pool in 0..2 {
        let info = cluster.get_in(pool, "o", V1).await.expect("copy");
        assert_eq!(info.user_tags, "a=1", "pool {pool}");
        assert_eq!(info.user_defined.get("x-amz-meta-keep").map(String::as_str), Some("same"), "pool {pool}");
    }
}

/// Writes the version in the two pools with the tags and the revision of the tags that each copy carries; the copy of the
/// first pool is the newer one. Returns it.
async fn write_tagged_copies(cluster: &Cluster, copies: [(&str, Option<&str>); 2]) -> ObjectInfo {
    let mut newest = None;
    for (pool, (tags, stamp)) in copies.into_iter().enumerate() {
        let mut user_defined = meta(&[("X-Amz-Tagging", tags)]);
        if let Some(stamp) = stamp {
            user_defined.insert(tagging_stamp_key(), stamp.to_string());
        }
        let age = if pool == 0 { 100 } else { 300 };
        let written = cluster.put_in(pool, "o", b"data", ObjectOptions { user_defined, ..Cluster::version_options(V1, age) }).await;
        newest.get_or_insert(written);
    }
    newest.expect("two copies")
}

/// An object whose copies carry different tags and revisions of them; returns the tags both copies hold after a change.
async fn tags_after_a_change(tag: &str, copies: [(&str, Option<&str>); 2]) -> [String; 2] {
    let cluster = Cluster::start(tag, 2).await;
    let newest = write_tagged_copies(&cluster, copies).await;
    assert_eq!(cluster.get_in(0, "o", V1).await.expect("copy").user_tags, copies[0].0, "the tags are stored as written");
    let (options, _) = change_of(V1, newest.mod_time, |info| {
        info.user_defined.insert("x-amz-meta-touched".to_string(), "yes".to_string());
    });
    update(&cluster, "o", options).await.expect("the change");
    [cluster.get_in(0, "o", V1).await.expect("copy").user_tags, cluster.get_in(1, "o", V1).await.expect("copy").user_tags]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_copy_with_the_latest_revision_of_the_tags_decides_them_for_all_copies() {
    // The newest copy holds the older revision of the tags.
    assert_eq!(tags_after_a_change("cons-tags-other-wins", [("a=1", Some(OLD_STAMP)), ("b=2", Some(NEW_STAMP))]).await, ["b=2", "b=2"]);
    // The newest copy holds the latest revision of the tags.
    assert_eq!(tags_after_a_change("cons-tags-first-wins", [("a=1", Some(NEW_STAMP)), ("b=2", Some(OLD_STAMP))]).await, ["a=1", "a=1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_whose_tags_have_no_revision_never_wins_over_a_copy_that_has_one() {
    assert_eq!(tags_after_a_change("cons-tags-unstamped", [("a=1", Some(OLD_STAMP)), ("b=2", None)]).await, ["a=1", "a=1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_that_the_callback_sets_replace_the_tags_of_every_copy() {
    let cluster = Cluster::start("cons-tags-callback", 2).await;
    let first = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1")]), ..Cluster::version_options(V1, 100) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1")]), ..Cluster::version_options(V1, 300) }).await;
    let (options, _) = change_of(V1, first.mod_time, |info| {
        info.user_defined.insert("X-Amz-Tagging".to_string(), "c=3".to_string());
        info.user_defined.insert(tagging_stamp_key(), NEW_STAMP.to_string());
    });

    update(&cluster, "o", options).await.expect("the change");

    for pool in 0..2 {
        assert_eq!(cluster.get_in(pool, "o", V1).await.expect("copy").user_tags, "c=3", "pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_state_of_every_copy_is_merged_into_all_of_them() {
    let cluster = Cluster::start("cons-meta-locks", 2).await;
    let newest = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("x-amz-object-lock-legal-hold", "ON")]), ..Cluster::version_options(V1, 100) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: compliance_lock(), ..Cluster::version_options(V1, 300) }).await;
    let (options, _) = change_of(V1, newest.mod_time, |info| {
        info.user_defined.insert("x-amz-meta-touched".to_string(), "yes".to_string());
    });

    update(&cluster, "o", options).await.expect("the change");

    for pool in 0..2 {
        let info = cluster.get_in(pool, "o", V1).await.expect("copy");
        assert_eq!(info.user_defined.get("x-amz-object-lock-legal-hold").map(String::as_str), Some("ON"), "pool {pool}");
        assert_eq!(info.user_defined.get("x-amz-object-lock-mode").map(String::as_str), Some("COMPLIANCE"), "pool {pool}");
    }
}

#[test]
fn the_lock_metadata_of_a_copy_is_replaced_by_the_merged_state_and_what_the_state_lacks_is_cleared() {
    let mut metadata = meta(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2030-01-01T00:00:00Z"), ("x-amz-object-lock-legal-hold", "ON"), ("x-amz-meta-other", "kept")]);
    let state = ObjectLockState { mode: "COMPLIANCE".to_string(), retain_until: "2031-01-01T00:00:00Z".to_string(), ..Default::default() };

    replace_object_lock_metadata(&mut metadata, &state);

    assert_eq!(metadata["x-amz-object-lock-mode"], "COMPLIANCE");
    assert_eq!(metadata["x-amz-object-lock-retain-until-date"], "2031-01-01T00:00:00Z");
    assert_eq!(metadata["x-amz-object-lock-legal-hold"], "", "a hold that the state lacks is cleared, not left behind");
    assert_eq!(metadata["x-amz-meta-other"], "kept");
    assert!(!metadata.contains_key(&format!("{RESERVED_METADATA_PREFIX_LOWER}objectlock-retention-timestamp")), "a timestamp that was never there is not invented");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replica_view_of_an_object_merges_its_copies_and_an_absent_one_is_not_found() {
    let cluster = Cluster::start("cons-replica-info", 2).await;
    let newest = cluster.put_null(1, "o", 100).await;
    cluster.put_null(0, "o", 300).await;
    let ctx = Ctx::background();

    // Without a version the null version is looked up.
    let info = cluster.pools().replica_object_info(&ctx, BUCKET, "o", ObjectOptions::default()).await.expect("the copies");
    assert_eq!(info.mod_time, newest.mod_time, "the newest copy leads");

    let error = cluster.pools().replica_object_info(&ctx, BUCKET, "absent", ObjectOptions::default()).await.expect_err("absent");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "the null version is absent: {error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replica_view_of_a_null_marker_is_a_method_that_is_not_allowed_and_carries_the_marker() {
    let cluster = Cluster::start("cons-replica-marker", 2).await;
    cluster.put_null(0, "o", 300).await;
    cluster.put_null(1, "o", 200).await;
    let marker = cluster.null_marker_in(1, "o", 100).await;
    assert!(marker.delete_marker);

    let error = cluster.pools().replica_object_info(&Ctx::background(), BUCKET, "o", ObjectOptions::default()).await.expect_err("a marker");

    assert!(s3lite_errkit::find::<_, MethodNotAllowed>(&error).is_some(), "{error:#}");
    assert!(s3lite_types::cmd::object_info_of_err(&error).is_some_and(|info| info.delete_marker));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_callback_that_clears_the_tags_clears_them_in_every_copy() {
    let cluster = Cluster::start("cons-tags-cleared", 2).await;
    let first = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1")]), ..Cluster::version_options(V1, 100) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1")]), ..Cluster::version_options(V1, 300) }).await;
    let (options, _) = change_of(V1, first.mod_time, |info| {
        info.user_defined.insert("X-Amz-Tagging".to_string(), String::new());
    });

    update(&cluster, "o", options).await.expect("the change");

    for pool in 0..2 {
        assert_eq!(cluster.get_in(pool, "o", V1).await.expect("copy").user_tags, "", "pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revision_of_the_tags_that_is_not_a_time_is_cleared_when_the_copies_are_changed() {
    let cluster = Cluster::start("cons-tags-garbage-revision", 2).await;
    let first = cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1")]), ..Cluster::version_options(V1, 100) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: meta(&[("X-Amz-Tagging", "a=1"), (&tagging_stamp_key(), "garbage")]), ..Cluster::version_options(V1, 300) }).await;
    let (options, runs) = change_of(V1, first.mod_time, |info| {
        info.user_defined.insert("x-amz-meta-touched".to_string(), "yes".to_string());
    });

    update(&cluster, "o", options).await.expect("the change");

    assert_eq!(runs.load(Ordering::SeqCst), 1);
    let copy = cluster.get_in(1, "o", V1).await.expect("copy");
    assert_eq!(copy.user_tags, "a=1");
    assert!(copy.user_defined.get(&tagging_stamp_key()).is_none_or(String::is_empty), "the revision that is not a time is not kept: {:?}", copy.user_defined.get(&tagging_stamp_key()));
}
