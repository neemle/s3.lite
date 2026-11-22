//! The decisions of the healing of a bucket across the sites: where the bucket is, what is done with a deleted one, with
//! what options a missing one is made, and how the failures of the steps are told.
use s3lite_service_core::cmd::AppState;
use crate::CONFIGURE_REPLICATION;
use s3lite_service_core::cmd::ENABLED_BUCKET_OBJECT_LOCK_CONFIG;
use std::collections::HashMap;
use s3lite_ports::cmd::MARK_DELETE;
use s3lite_ports::cmd::NO_OP;
use s3lite_ports::cmd::PURGE;
use crate::SiteReplicationSys;
use crate::SrBucketMetaInfo;
use crate::SrBucketStatsSummary;
use crate::SrState;
use crate::SrStatusInfo;
use anyhow::anyhow;
use s3lite_service_core::cmd::SrDeps;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn summary(has_bucket: bool, marked_deleted: bool, created: i64, deleted: i64) -> SrBucketStatsSummary {
    let mut summary = SrBucketStatsSummary::default();
    summary.has_bucket = has_bucket;
    summary.bucket_marked_deleted = marked_deleted;
    summary.meta.sr_bucket_info.created_at = at(created);
    summary.meta.sr_bucket_info.deleted_at = at(deleted);
    summary
}

fn stats(entries: Vec<(&str, SrBucketStatsSummary)>) -> HashMap<String, SrBucketStatsSummary> {
    entries.into_iter().map(|(id, summary)| (id.to_string(), summary)).collect()
}

#[test]
fn the_most_recent_time_ignores_a_zero_time() {
    assert_eq!(most_recent_time(at(5), at(9)), at(9));
    assert_eq!(most_recent_time(at(9), at(5)), at(9));
    assert_eq!(most_recent_time(Timestamp::default(), at(5)), at(5));
    assert_eq!(most_recent_time(at(5), Timestamp::default()), at(5));
}

#[test]
fn a_bucket_is_surveyed_by_the_sites_that_have_it_and_the_site_that_changed_it_last() {
    let presence = BucketPresence::survey(&stats(vec![("a", summary(true, false, 10, 0)), ("b", summary(false, true, 10, 30)), ("c", summary(false, false, 0, 0))]));
    assert_eq!(presence.latest_id, "b", "the deletion of b is the latest change");
    assert_eq!(presence.last_update, at(30));
    assert_eq!(presence.with_bucket, vec!["a".to_string()]);
    assert_eq!(presence.missing_bucket.len(), 2);
    assert_eq!(presence.deleted_count, 1);
}

#[test]
fn the_deletion_of_a_bucket_is_marked_purged_or_left_as_it_is() {
    let all_marked = BucketPresence::survey(&stats(vec![("a", summary(true, true, 1, 2)), ("b", summary(true, true, 1, 2))]));
    assert_eq!(all_marked.delete_op(2), NO_OP, "every site still has the bucket and marks it deleted");
    let all_gone = BucketPresence::survey(&stats(vec![("a", summary(false, true, 1, 2)), ("b", summary(false, true, 1, 2))]));
    assert_eq!(all_gone.delete_op(2), PURGE, "no site has the bucket: the markers are purged");
    let mixed = BucketPresence::survey(&stats(vec![("a", summary(true, false, 1, 2)), ("b", summary(false, true, 1, 2))]));
    assert_eq!(mixed.delete_op(2), MARK_DELETE, "the sites that have the bucket mark it deleted");
}

fn heal<'a>(site: &'a SiteReplicationSys, info: &'a SrStatusInfo, latest_meta: SrBucketMetaInfo, missing: Vec<String>) -> BucketHeal<'a> {
    let presence = BucketPresence { missing_bucket: missing, ..Default::default() };
    BucketHeal { site, state: SrState::default(), info, bucket: "photos", presence, latest_meta, latest_peer_name: "site-a".to_string() }
}

fn site() -> SiteReplicationSys {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let site = SiteReplicationSys::default();
    site.set_deps(SrDeps::of(app));
    site
}

fn locked_meta(config: &[u8]) -> SrBucketMetaInfo {
    let mut meta = SrBucketMetaInfo::default();
    meta.sr_bucket_info.created_at = at(1_700_000_000);
    meta.sr_bucket_info.object_lock_config = Some(base64::engine::general_purpose::STANDARD.encode(config));
    meta
}

#[test]
fn a_missing_bucket_is_made_with_versioning_and_with_the_lock_of_the_latest_site() {
    let (site, info) = (site(), SrStatusInfo::default());
    let locked = heal(&site, &info, locked_meta(&ENABLED_BUCKET_OBJECT_LOCK_CONFIG), Vec::new());
    let (options, map) = locked.make_bucket_options().expect("options");
    assert!(options.versioning_enabled && options.lock_enabled);
    assert_eq!(map.get("lockEnabled").map(String::as_str), Some("true"));
    assert_eq!(map.get("versioningEnabled").map(String::as_str), Some("true"));
    assert!(map.contains_key("createdAt"));

    let other_lock = heal(&site, &info, locked_meta(b"<ObjectLockConfiguration/>"), Vec::new());
    let (options, map) = other_lock.make_bucket_options().expect("options");
    assert!(!options.lock_enabled && !map.contains_key("lockEnabled"), "only a lock that is just enabled is taken over");

    let mut broken = locked_meta(b"x");
    broken.sr_bucket_info.object_lock_config = Some("not base64!".to_string());
    assert!(heal(&site, &info, broken, Vec::new()).make_bucket_options().is_err());
    let unlocked = heal(&site, &info, SrBucketMetaInfo::default(), Vec::new());
    assert!(!unlocked.make_bucket_options().expect("options").0.lock_enabled);
}

#[tokio::test]
async fn the_failures_of_the_steps_name_the_site_that_failed() {
    let (site, info) = (site(), SrStatusInfo::default());
    let local = vec![site.deployment_id()];
    let healing = heal(&site, &info, SrBucketMetaInfo::default(), local);
    assert!(healing.failure_of_local_heal(CONFIGURE_REPLICATION, anyhow!("disk full")).to_string().contains("error healing bucket for site replication disk full"));
    // no object layer is installed: the local steps fail and say so
    assert!(healing.create_missing().await.unwrap_err().to_string().contains("error healing bucket"));
    assert!(healing.delete_locally().await.is_err());
    let marked = BucketHeal { presence: BucketPresence { with_bucket: vec![site.deployment_id()], ..Default::default() }, ..healing };
    assert!(marked.mark_deleted().await.is_err());
}
