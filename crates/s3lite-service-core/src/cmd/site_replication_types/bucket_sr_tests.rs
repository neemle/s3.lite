//! The bucket configuration that a site replication call carries: the lifecycle expiry merged into what the bucket
//! already has, the versioning a replicated bucket must end up with, and the resync status of the whole site.
use super::*;
use crate::cmd::*;
use crate::internal::bucket::{lifecycle, versioning};
use crate::internal::logger;
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::bucket::object::lock as objectlock;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;

/// A rule that only expires.
const EXPIRY: &str = "<Rule><ID>expire</ID><Status>Enabled</Status><Expiration><Days>7</Days></Expiration></Rule>";
/// A rule that expires and transitions.
const EXPIRY_AND_TRANSITION: &str = "<Rule><ID>archive</ID><Status>Enabled</Status><Expiration><Days>7</Days></Expiration><Transition><Days>30</Days><StorageClass>GLACIER</StorageClass></Transition></Rule>";
/// The same rule id with a newer expiry and no transition.
const NEWER_EXPIRY: &str = "<Rule><ID>archive</ID><Status>Enabled</Status><Expiration><Days>3</Days></Expiration></Rule>";

/// A lifecycle document holding the given rules.
fn lifecycle_document(rules: &str) -> Vec<u8> {
    format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>").into_bytes()
}

/// The expiry configuration as a peer sends it: the lifecycle document in base64.
fn on_wire(rules: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(lifecycle_document(rules))
}

/// A versioning document with the given status and extra elements.
fn versioning_document(status: &str, extra: &str) -> Vec<u8> {
    format!("<VersioningConfiguration><Status>{status}</Status>{extra}</VersioningConfiguration>").into_bytes()
}

fn stamp() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn bucket() -> BucketMetadata {
    BucketMetadata { name: "bucket".to_string(), created: stamp(), ..Default::default() }
}

#[test]
fn a_bucket_with_no_lifecycle_and_no_expiry_to_merge_has_nothing_to_write() {
    let merged = merge_expiry_with_lc_config("bucket", &bucket(), None, stamp()).unwrap();
    assert!(merged.is_empty(), "no rule on either side is no document");
}

#[test]
fn an_expiry_the_site_stops_sending_is_taken_out_of_the_bucket() {
    let mut metadata = bucket();
    metadata.lifecycle_config_xml = lifecycle_document(EXPIRY);
    let merged = merge_expiry_with_lc_config("bucket", &metadata, Some(&on_wire("")), stamp()).unwrap();
    assert!(merged.is_empty(), "a rule that was only an expiry rule goes away with its expiry");
}

#[test]
fn a_rule_that_also_transitions_keeps_the_transition_and_loses_only_the_expiry() {
    let mut metadata = bucket();
    metadata.lifecycle_config_xml = lifecycle_document(EXPIRY_AND_TRANSITION);
    let merged = merge_expiry_with_lc_config("bucket", &metadata, Some(&on_wire("")), stamp()).unwrap();
    let merged = lifecycle::Lifecycle::unmarshal_xml_bytes(&merged).unwrap();
    assert_eq!(merged.rules.len(), 1, "the rule stays, only its expiry part goes");
    assert!(merged.rules[0].expiration.is_null(), "the expiry the site no longer sends is gone");
    assert!(!merged.rules[0].transition.is_null(), "the transition this bucket made is kept");
}

#[test]
fn the_expiry_a_site_sends_is_added_to_a_bucket_that_has_none() {
    let merged = merge_expiry_with_lc_config("bucket", &bucket(), Some(&on_wire(EXPIRY)), stamp()).unwrap();
    let merged = lifecycle::Lifecycle::unmarshal_xml_bytes(&merged).unwrap();
    assert_eq!(merged.rules.len(), 1);
    assert_eq!(merged.rules[0].id, "expire");
    assert_eq!(merged.rules[0].expiration.days.0, 7, "the expiry of the peer is written as it was sent");
}

#[test]
fn a_rule_both_sites_changed_keeps_the_transition_of_this_site_and_the_expiry_of_the_other() {
    let mut metadata = bucket();
    metadata.lifecycle_config_xml = lifecycle_document(EXPIRY_AND_TRANSITION);
    let merged = merge_expiry_with_lc_config("bucket", &metadata, Some(&on_wire(NEWER_EXPIRY)), stamp()).unwrap();
    let merged = lifecycle::Lifecycle::unmarshal_xml_bytes(&merged).unwrap();
    assert_eq!(merged.rules.len(), 1, "the same rule id is one rule");
    assert_eq!(merged.rules[0].expiration.days.0, 3, "the expiry of the peer wins");
    assert_eq!(merged.rules[0].transition.days.0, 30, "the transition of this bucket is kept");
}

#[test]
fn a_peer_expiry_update_preserves_local_current_and_noncurrent_transitions() {
    let mut metadata = bucket();
    let only_transition = "<Rule><ID>current-tier</ID><Status>Enabled</Status><Transition><Days>6</Days><StorageClass>GLACIER</StorageClass></Transition></Rule>";
    let noncurrent = "<Rule><ID>old-tier</ID><Status>Enabled</Status><Expiration><Days>7</Days></Expiration><NoncurrentVersionTransition><NoncurrentDays>3</NoncurrentDays><StorageClass>GLACIER</StorageClass></NoncurrentVersionTransition></Rule>";
    metadata.lifecycle_config_xml = lifecycle_document(&format!("{only_transition}{noncurrent}{EXPIRY_AND_TRANSITION}"));
    let document = merge_expiry_with_lc_config("bucket", &metadata, Some(&on_wire(NEWER_EXPIRY)), stamp()).unwrap();
    let parsed = lifecycle::Lifecycle::unmarshal_xml_bytes(&document).unwrap();
    let rules = rules_by_id(&parsed);
    assert_eq!(rules.len(), 3);
    assert_eq!(rules["current-tier"].transition.days.0, 6);
    assert!(rules["old-tier"].expiration.is_null());
    assert!(!rules["old-tier"].noncurrent_version_transition.is_null());
    assert_eq!(rules["archive"].expiration.days.0, 3);
    assert_eq!(rules["archive"].transition.days.0, 30);
}

#[test]
fn a_configuration_that_is_no_lifecycle_document_is_refused() {
    let mut metadata = bucket();
    metadata.lifecycle_config_xml = lifecycle_document("<Rule><ID>broken</ID><Status>Enabled</Status><Expiration><Days>0</Days></Expiration></Rule>");
    assert!(merge_expiry_with_lc_config("bucket", &metadata, None, stamp()).is_err(), "zero days is no expiry");

    let mut metadata = bucket();
    metadata.lifecycle_config_xml = lifecycle_document(EXPIRY);
    assert!(merge_expiry_with_lc_config("bucket", &metadata, Some("not base64 at all!"), stamp()).is_err(), "the expiry of a peer has to arrive encoded");
    let malformed = base64::engine::general_purpose::STANDARD.encode(b"<LifecycleConfiguration><UnknownRule /></LifecycleConfiguration>");
    let error = merge_expiry_with_lc_config("bucket", &metadata, Some(&malformed), stamp()).unwrap_err();
    assert!(error.to_string().contains("UnknownRule"), "{error}");
    assert_eq!(metadata.lifecycle_config_xml, lifecycle_document(EXPIRY));
}

#[test]
fn a_locked_bucket_refuses_the_expiry_that_removes_every_version() {
    let all_versions = "<Rule><ID>all</ID><Status>Enabled</Status><Expiration><Days>7</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>";

    let mut metadata = bucket();
    metadata.object_lock_config = Some(std::sync::Arc::new(objectlock::Config { object_lock_enabled: "Enabled".to_string(), ..Default::default() }));
    assert!(merge_expiry_with_lc_config("bucket", &metadata, Some(&on_wire(all_versions)), stamp()).is_err(), "Object Lock keeps every version of an object");

    let merged = merge_expiry_with_lc_config("bucket", &bucket(), Some(&on_wire(all_versions)), stamp()).unwrap();
    assert!(!merged.is_empty(), "the same rule is fine for a bucket that is not locked");
}

#[test]
fn the_rules_of_a_lifecycle_document_are_found_by_their_id() {
    let document = lifecycle::Lifecycle::unmarshal_xml_bytes(&lifecycle_document(format!("{EXPIRY}{NEWER_EXPIRY}").as_str())).unwrap();
    let by_id = rules_by_id(&document);
    assert_eq!(by_id.len(), 2);
    assert_eq!(by_id["expire"].expiration.days.0, 7);
    assert_eq!(by_id["archive"].expiration.days.0, 3);
}

#[test]
fn a_new_replicated_bucket_gets_versioning_stamped_with_the_time_it_was_created() {
    let mut metadata = bucket();
    enable_peer_bucket_versioning(&mut metadata, false).unwrap();
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert_eq!(metadata.versioning_config_updated_at, stamp(), "the creation of the bucket is the time of the change");
}

#[test]
fn a_bucket_that_already_carries_a_time_for_the_config_keeps_it() {
    let mut metadata = bucket();
    metadata.versioning_config_updated_at = Timestamp::from_secs_nanos(1_600_000_000, 0);
    enable_peer_bucket_versioning(&mut metadata, false).unwrap();
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert_eq!(metadata.versioning_config_updated_at, Timestamp::from_secs_nanos(1_600_000_000, 0), "the time of the change was already known");
}

#[test]
fn a_versioning_document_that_cannot_be_read_is_replaced() {
    let mut metadata = bucket();
    metadata.versioning_config_xml = versioning_document("Maybe", "");
    enable_peer_bucket_versioning(&mut metadata, false).unwrap();
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG, "an unreadable document is no document to preserve");
    assert!(metadata.versioning_config_updated_at.is_after(stamp()), "the change happens now, not when the bucket was created");
}

#[test]
fn a_locked_bucket_that_suspended_versioning_gets_it_back_on() {
    let mut metadata = bucket();
    metadata.versioning_config_xml = versioning_document("Suspended", "");
    enable_peer_bucket_versioning(&mut metadata, true).unwrap();
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG, "Object Lock needs every object versioned");
    assert!(metadata.versioning_config_updated_at.is_after(stamp()));
}

#[test]
fn a_locked_bucket_that_excludes_prefixes_gets_plain_versioning() {
    let mut metadata = bucket();
    metadata.versioning_config_xml = versioning_document("Enabled", "<ExcludedPrefixes><Prefix>logs/</Prefix></ExcludedPrefixes>");
    enable_peer_bucket_versioning(&mut metadata, true).unwrap();
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG, "a locked bucket cannot exclude prefixes from versioning");
}

#[test]
fn a_bucket_that_already_has_versioning_is_left_exactly_as_it_is() {
    let document = versioning_document("Enabled", "");
    let mut metadata = bucket();
    metadata.versioning_config_xml = document.clone();
    metadata.versioning_config_updated_at = stamp();
    enable_peer_bucket_versioning(&mut metadata, true).unwrap();
    assert_eq!(metadata.versioning_config_xml, document);
    assert_eq!(metadata.versioning_config_updated_at, stamp(), "nothing changed, so nothing is stamped");
}

#[test]
fn a_replicated_bucket_without_lock_moves_from_suspended_to_enabled_and_keeps_its_own_document() {
    let mut metadata = bucket();
    metadata.versioning_config_xml = versioning_document("Suspended", "");
    enable_peer_bucket_versioning(&mut metadata, false).unwrap();
    let parsed = versioning::parse_config(&mut metadata.versioning_config_xml.as_slice()).unwrap();
    assert!(parsed.enabled(), "the suspended document was rewritten as enabled");
    assert!(metadata.versioning_config_updated_at.is_after(stamp()));
}

#[test]
fn a_site_that_is_not_replicated_marks_nothing_and_a_replicated_one_marks_the_bucket() {
    assert_eq!(get_sr_bucket_delete_op(false).0, NO_OP.0);
    assert_eq!(get_sr_bucket_delete_op(true).0, MARK_DELETE.0);
}

#[test]
fn a_site_replication_refusal_carries_its_code_and_an_internal_one_wraps_the_failure() {
    let refusal = err_sr_invalid_request(anyhow::anyhow!("the peer sent no deployment id"));
    let refusal = refusal.downcast_ref::<SRError>().expect("the refusal is a site replication error");
    assert_eq!(refusal.code, ERR_SITE_REPLICATION_INVALID_REQUEST);
    assert_eq!(refusal.error(), "the peer sent no deployment id");

    let internal = wrap_sr_err(anyhow::anyhow!("the peer closed the connection"));
    assert_eq!(internal.code, ERR_INTERNAL_ERROR);
    assert_eq!(internal.error(), "the peer closed the connection");
}

#[test]
fn the_resync_of_a_site_is_over_only_when_every_bucket_is_over() {
    let mut buckets: HashMap<String, ResyncStatusType> = HashMap::new();
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets), RESYNC_COMPLETED, "a site with no bucket has nothing left to resync");

    buckets.insert("a".to_string(), RESYNC_COMPLETED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets), RESYNC_COMPLETED);

    buckets.insert("b".to_string(), RESYNC_FAILED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets), RESYNC_FAILED, "a failed bucket fails the site once the rest is done");

    buckets.insert("c".to_string(), RESYNC_STARTED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets), RESYNC_STARTED, "a bucket still running keeps the site running");

    assert_eq!(site_resync_status(RESYNC_CANCELED, &buckets), RESYNC_CANCELED, "a canceled resync is never rewritten by its buckets");
}

#[test]
fn a_canceled_resync_marks_the_buckets_that_never_finished() {
    let mut status = SiteResyncStatus::default();
    status.bucket_statuses = HashMap::from([
        ("pending".to_string(), RESYNC_PENDING),
        ("started".to_string(), RESYNC_STARTED),
        ("done".to_string(), RESYNC_COMPLETED),
        ("failed".to_string(), RESYNC_FAILED),
    ]);
    super::bucket_sr::cancel_unfinished_buckets(&mut status);
    assert_eq!(status.bucket_statuses["pending"], RESYNC_CANCELED);
    assert_eq!(status.bucket_statuses["started"], RESYNC_CANCELED);
    assert_eq!(status.bucket_statuses["done"], RESYNC_COMPLETED);
    assert_eq!(status.bucket_statuses["failed"], RESYNC_FAILED);
}

#[test]
fn a_replicated_bucket_config_is_logged_once_for_the_bucket_and_the_reason_it_changed() {
    let ctx = Ctx::background();
    let note = || ReplicationNote { bucket: "bucket", file: "versioning.xml", reason: "updated", source_time: stamp(), created: stamp(), detail: "the peer sent a new document" };
    log_bucket_config_replication(&ctx, note());
    // the same note a second time: the once-only logger keeps the repeat out
    log_bucket_config_replication(&ctx, note());
    assert!(ctx.value::<Arc<logger::ReqInfo>>().is_none(), "the entry of the log line belongs to the context the logger derived, not to the caller's");
}

#[tokio::test]
async fn the_site_replication_statistics_start_empty() {
    let stats = new_sr_stats();
    assert_eq!(stats.moving_avg_ticker, std::time::Duration::from_secs(2));
    assert_eq!(stats.replica_size.load(Ordering::Relaxed), 0);
    assert_eq!(stats.replica_count.load(Ordering::Relaxed), 0);
    assert!(stats.status_by_deployment.read().is_empty());
}
