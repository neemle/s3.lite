use super::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::target_workflow_tests::{app_with_events, planned_at, remote};
use crate::internal::bucket::replication;
use crate::bucket_replication::bucket_diff_tests::Prefixes;
use crate::bucket_replication::object_doubles_tests::{with_replication_state, SourceObjects};
use s3lite_ctx::Ctx;

#[test]
fn a_target_lacks_the_version_when_it_says_so_or_has_no_quorum_and_not_for_any_other_error() {
    for error in [
        anyhow::Error::new(ObjectNotFound::default()),
        anyhow::Error::new(VersionNotFound::default()),
        anyhow::Error::new(InsufficientReadQuorum::default()),
        anyhow::Error::new(InsufficientWriteQuorum::default()),
    ] {
        assert!(target_lacks_version(&error), "{error:#}");
    }
    assert!(!target_lacks_version(&anyhow!("access denied")));
}

#[test]
fn the_metadata_of_a_copy_keeps_the_standard_classes_and_drops_the_tiers() {
    let object = |class: &str| ObjectInfo { storage_class: class.to_string(), e_tag: "etag".to_string(), content_type: "text/plain".to_string(), content_encoding: "gzip".to_string(), ..Default::default() };
    for class in [storageclass::RRS, storageclass::STANDARD] {
        let metadata = get_copy_obj_metadata(&object(class), "");
        assert_eq!(metadata.get(xhttp::AMZ_STORAGE_CLASS).map(String::as_str), Some(class));
    }
    assert!(!get_copy_obj_metadata(&object("GLACIER"), "").contains_key(xhttp::AMZ_STORAGE_CLASS), "a tier of the source is not copied");
    assert_eq!(get_copy_obj_metadata(&object("GLACIER"), storageclass::RRS).get(xhttp::AMZ_STORAGE_CLASS).map(String::as_str), Some(storageclass::RRS), "the class the target asks for wins");
    let metadata = get_copy_obj_metadata(&object(""), "");
    assert_eq!(metadata.get(xhttp::CONTENT_ENCODING).map(String::as_str), Some("gzip"));
    assert_eq!(metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some(replication::REPLICA.string().as_str()));
}

#[test]
fn a_metadata_copy_requests_replacement_of_the_replicas_metadata_and_tags() {
    let source = ObjectInfo {
        user_defined: HashMap::from([("X-Amz-Meta-Owner".into(), "reports".into())]),
        user_tags: "state=published".into(),
        ..Default::default()
    };
    let headers = get_copy_obj_metadata(&source, "");
    assert_eq!(headers.get("X-Amz-Meta-Owner").map(String::as_str), Some("reports"));
    assert_eq!(headers.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("state=published"));
    assert_eq!(headers.get(xhttp::AMZ_TAG_DIRECTIVE).map(String::as_str), Some("REPLACE"));
    assert_eq!(headers.get(xhttp::AMZ_METADATA_DIRECTIVE).map(String::as_str), Some("REPLACE"));
}

#[test]
fn only_the_entries_the_replication_keeps_in_sync_are_compared_and_an_empty_lock_is_no_entry() {
    let entries = vec![
        (xhttp::AMZ_OBJECT_LOCK_MODE, String::new()),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, String::new()),
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, String::new()),
        ("X-Amz-Meta-Color", "blue".to_string()),
        ("Content-Type", "text/plain".to_string()),
    ];
    let compared = comparable_metadata(entries.into_iter());
    let mut keys: Vec<_> = compared.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["x-amz-meta-color", "x-amz-object-lock-legal-hold"]);
}

/// The bucket of these tests.
const BUCKET: &str = "photos";
/// The destination one rule of these tests replicates to.
const ARN: &str = "arn:s3lite:replication::west:replica-bucket";

/// The replication config of a bucket: one enabled rule that replicates deletes under `prefix` to `ARN`.
fn rule_under(prefix: &str) -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            filter: replication::Filter { prefix: prefix.to_string(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// A delete request of the object `name` of `BUCKET`.
fn delete_of(name: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: name.into(), ..Default::default() }, ..Default::default() }
}

#[tokio::test]
async fn a_replication_config_the_node_cannot_read_counts_as_no_config_at_all() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs { unreadable: vec![BUCKET.into()], ..Default::default() });

    assert!(configured_replication(&app.buckets, &Ctx::background(), BUCKET).await.is_none(), "a configuration that cannot be read is not an absence of replication, but the caller is left with no config");
}

#[tokio::test]
async fn a_delete_only_qualifies_for_replication_under_the_prefix_of_a_rule_of_its_bucket() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("year/")));

    assert!(has_replication_rules(&app.buckets, &Ctx::background(), BUCKET, &[delete_of("docs/notes.md"), delete_of("year/report.csv")]).await, "one object under the prefix of the rule is enough");
    assert!(!(has_replication_rules(&app.buckets, &Ctx::background(), BUCKET, &[delete_of("docs/notes.md")]).await), "an object outside the prefix of every rule is not replicated");
    assert!(!(has_replication_rules(&app.buckets, &Ctx::background(), "elsewhere", &[delete_of("year/report.csv")]).await), "a bucket with no replication config has no active rule");
}

#[tokio::test]
async fn a_delete_of_a_bucket_without_a_replication_config_decides_no_target() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    let (request, version, options) = (delete_of("year/report.csv"), ObjectInfo { delete_marker: true, ..Default::default() }, ObjectOptions { versioned: true, ..Default::default() });
    let check = DeleteCheck { bucket: BUCKET, request: &request, version: &version, options: &options, lookup_error: None };

    let decision = check_replicate_delete(app, &Ctx::background(), &check).await;
    assert!(decision.targets_map.is_empty(), "a bucket that replicates nowhere has no target to delete at");
}

#[tokio::test]
async fn a_delete_whose_version_lookup_failed_is_decided_from_what_the_version_records() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("year/")));
    let lookup = anyhow::Error::new(ObjectNotFound::default());
    let (request, version, options) = (delete_of("year/report.csv"), ObjectInfo { delete_marker: true, replication_status_internal: format!("{ARN}=FAILED;"), ..Default::default() }, ObjectOptions { versioned: true, ..Default::default() });
    let check = DeleteCheck { bucket: BUCKET, request: &request, version: &version, options: &options, lookup_error: Some(&lookup) };

    let decision = check_replicate_delete(app, &Ctx::background(), &check).await;
    let target = decision.targets_map.get(ARN).expect("the delete of a marker the rule covers is decided for the target of the rule");
    assert!(target.replicate, "the rule replicates delete markers, so the delete goes to the target although its version could not be read");
    assert!(!target.synchronous, "a delete whose version was not read is never a synchronous replication");
}

#[tokio::test]
async fn a_delete_that_is_itself_a_replication_request_decides_no_target() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("year/")));
    let (request, version, options) = (delete_of("year/report.csv"), ObjectInfo { delete_marker: true, ..Default::default() }, ObjectOptions { replication_request: true, versioned: true, ..Default::default() });
    let check = DeleteCheck { bucket: BUCKET, request: &request, version: &version, options: &options, lookup_error: None };

    let decision = check_replicate_delete(app, &Ctx::background(), &check).await;
    assert!(decision.targets_map.is_empty(), "a delete that arrived as a replication is not replicated on again");
}

#[tokio::test]
async fn a_delete_of_a_version_that_records_neither_a_marker_nor_a_purge_decides_no_target() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("year/")));
    let lookup = anyhow::Error::new(ObjectNotFound::default());
    let (request, version, options) = (delete_of("year/report.csv"), ObjectInfo::default(), ObjectOptions { versioned: true, ..Default::default() });
    let check = DeleteCheck { bucket: BUCKET, request: &request, version: &version, options: &options, lookup_error: Some(&lookup) };

    let decision = check_replicate_delete(app, &Ctx::background(), &check).await;
    assert!(decision.targets_map.is_empty(), "a version the lookup could not read, that is no marker and that records no purge of its own, is not a delete any replica waits for");
}

/// The write of a version as `must_replicate` sees it: `status` is the replication header of the request,
/// `replication_request` that the write itself arrived as a replication.
fn write_of(op_type: replication::Type, status: &str, replication_request: bool) -> MustReplicateOptions {
    MustReplicateOptions {
        meta: if status.is_empty() { HashMap::new() } else { HashMap::from([(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), status.to_string())]) },
        status: replication::StatusType::default(),
        op_type,
        replication_request,
    }
}

/// A node that can replicate a write of `BUCKET`: its object layer is up, its rule covers the whole bucket and
/// every prefix is versioned except the ones `unversioned` names.
fn write_node(config: replication::Config, unversioned: Vec<String>) -> &'static AppState {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config));
    with_replication_state(app);
    app.infra.objects.svc_set(Some(Arc::new(SourceObjects::default()) as Arc<dyn ObjectLayer>));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Prefixes { suspended: unversioned }) as Arc<dyn BucketVersioningHandle>));
    app
}

#[tokio::test]
async fn a_write_of_a_node_whose_object_layer_is_not_up_yet_decides_no_target() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("")));
    with_replication_state(app);

    let decision = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", false)).await;
    assert!(decision.targets_map.is_empty(), "a node that cannot read the version has nothing to send: not even a target waiting for a pending replication");
}

#[tokio::test]
async fn a_write_of_a_prefix_the_bucket_keeps_out_of_versioning_is_never_replicated() {
    let app = write_node(rule_under(""), vec!["legacy/".to_string()]);

    let excluded = must_replicate(app, &Ctx::background(), BUCKET, "legacy/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", false)).await;
    assert!(excluded.targets_map.is_empty(), "a prefix the bucket versioning extension keeps out of versioning is outside server-side replication, whatever the rule of the bucket says");

    let versioned = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", false)).await;
    let target = versioned.targets_map.get(ARN).expect("the same rule does decide a version of a prefix the bucket does version");
    assert!(target.replicate);
}

#[tokio::test]
async fn a_write_that_arrived_as_a_replica_is_never_replicated_on_again() {
    let app = write_node(rule_under(""), Vec::new());

    let copy = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "REPLICA", false)).await;
    assert!(copy.targets_map.is_empty(), "a version that came from another cluster is not copied back over the wire");
}

#[tokio::test]
async fn a_write_that_is_itself_a_replication_request_starts_no_new_replication() {
    let app = write_node(rule_under(""), Vec::new());

    let decision = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", true)).await;
    assert!(decision.targets_map.is_empty(), "a write that came in as a replication of another cluster never decides a replication of its own");
}

#[tokio::test]
async fn the_metadata_of_a_replica_reaches_the_other_cluster_only_when_the_rule_allows_replica_changes() {
    let app = write_node(rule_under(""), Vec::new());
    let not_allowed = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::METADATA_REPLICATION_TYPE, "REPLICA", false)).await;
    let target = not_allowed.targets_map.get(ARN).expect("a metadata write is looked at under the rule even at a replica");
    assert!(!target.replicate, "the rule says nothing about changes made at a replica, so they stay there");

    let mut rule = rule_under("");
    rule.rules[0].source_selection_criteria.replica_modifications.status = replication::ENABLED.into();
    let app = write_node(rule, Vec::new());
    let allowed = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::METADATA_REPLICATION_TYPE, "REPLICA", false)).await;
    let target = allowed.targets_map.get(ARN).expect("the rule of the bucket names its replica");
    assert!(target.replicate, "the rule replicates changes made at a replica, so the metadata goes on to the other cluster");
}

#[tokio::test]
async fn a_new_version_is_replicated_to_the_target_of_the_rule_and_only_a_registered_sync_target_makes_it_synchronous() {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, rule_under("")));
    let registry = with_replication_state(app);
    app.infra.objects.svc_set(Some(Arc::new(SourceObjects::default()) as Arc<dyn ObjectLayer>));

    let unregistered = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", false)).await;
    let target = unregistered.targets_map.get(ARN).expect("the rule of the bucket names its replica");
    assert!(target.replicate, "a new version of a bucket with an enabled rule is replicated");
    assert!(!target.synchronous, "no replica is registered for the bucket, so the write cannot wait for one");

    registry.update_all_targets(BUCKET, Some(&admin_types::BucketTargets {
        targets: vec![admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), replication_sync: true, ..Default::default() }],
    }));
    let registered = must_replicate(app, &Ctx::background(), BUCKET, "year/report.csv", write_of(replication::OBJECT_REPLICATION_TYPE, "", false)).await;
    let target = registered.targets_map.get(ARN).expect("the rule still names the same replica");
    assert!(target.replicate && target.synchronous, "the registered replica is a synchronous one, so the write waits for it");
}

#[tokio::test]
async fn a_down_answer_marks_an_online_endpoint_offline_and_leaves_one_that_is_offline_alone() {
    let (app, _) = app_with_events();
    with_replication_state(app);
    let (online, _) = remote(Vec::new());
    let (already, _) = planned_at("silent.example.test", "arn:disabled", Vec::new());
    let down = anyhow::anyhow!("dial tcp: replica.example.test:443: connection refused");
    let health = &app.repl.bucket_target_sys;

    // The registry learns an endpoint from its first probe; only after that can a failure hold it offline.
    health.is_offline(&online.endpoint_url());
    health.is_offline(&already.endpoint_url());
    tokio::task::yield_now().await;
    health.mark_offline(&already.endpoint_url());
    assert!(health.is_offline(&already.endpoint_url()), "this endpoint is already held offline");
    assert!(!health.is_offline(&online.endpoint_url()), "and this one is still online");

    mark_offline_when_down(&app.repl, &already, &down);
    assert!(health.is_offline(&already.endpoint_url()), "an endpoint that is offline already is not marked offline again");
    mark_offline_when_down(&app.repl, &online, &down);
    assert!(health.is_offline(&online.endpoint_url()), "the first down answer for an online endpoint marks it offline");
}
