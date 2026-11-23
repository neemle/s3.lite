use crate::fixture::{
    Cluster, Failure, V1, V2, compliance_lock, delete_of, metadata_gate, precondition,
    replication_to, retention_gate,
};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectLocked;
use s3lite_types::reloc::replication::ReplicateDecision;

#[tokio::test(flavor = "multi_thread")]
async fn a_refusing_retention_gate_runs_once_on_the_version_and_nothing_is_deleted() {
    let cluster = Cluster::start("cons-gate-refuses", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (gate, log) = retention_gate(true);

    let error = cluster.delete("o", ObjectOptions { eval_retention_bypass_fn: Some(gate), ..delete_of(V1) }).await.expect_err("the gate refuses");

    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some(), "{error:#}");
    let log = log.lock().clone();
    assert_eq!(log.len(), 1, "once, not once per pool");
    assert_eq!((log[0].info.version_id.as_str(), log[0].failure), (V1, Failure::Absent));
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_accepting_retention_gate_lets_the_version_go_from_every_pool_after_one_look() {
    let cluster = Cluster::start("cons-gate-accepts", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (gate, log) = retention_gate(false);

    cluster.delete("o", ObjectOptions { eval_retention_bypass_fn: Some(gate), ..delete_of(V1) }).await.expect("the delete");

    assert_eq!(log.lock().len(), 1);
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unqualified_delete_judges_the_latest_version_of_the_object() {
    let cluster = Cluster::start("cons-gate-latest", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);

    cluster.delete("o", ObjectOptions { versioned: true, check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() }).await.expect("the delete");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].info.version_id.as_str(), log[0].failure), (V2, Failure::Absent));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gate_is_handed_the_marker_that_is_the_latest_version_as_a_version_that_is_not_found() {
    let cluster = Cluster::start("cons-gate-marker-latest", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let marker = cluster.marker_in(1, "o", 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);

    cluster.delete("o", ObjectOptions { versioned: true, check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() }).await.expect("the delete");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert!(log[0].info.delete_marker);
    assert_eq!(log[0].info.version_id, marker.version_id);
    assert_eq!(log[0].failure, Failure::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gate_is_handed_a_marker_that_is_addressed_by_its_version_as_a_method_that_is_not_allowed() {
    let cluster = Cluster::start("cons-gate-marker-addressed", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let marker = cluster.marker_in(1, "o", 100).await;
    let (gate, log) = retention_gate(false);

    cluster.delete("o", ObjectOptions { eval_retention_bypass_fn: Some(gate), ..delete_of(&marker.version_id) }).await.expect("the marker is removed");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert!(log[0].info.delete_marker);
    assert_eq!(log[0].failure, Failure::MethodNotAllowed);
    assert_eq!(cluster.info("o", "").await.expect("the object is the latest version again").version_id, V2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gate_is_handed_a_marker_that_is_deleted_as_a_marker_as_a_version_that_is_not_found() {
    let cluster = Cluster::start("cons-gate-marker-replica", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 200).await;
    let marker = cluster.marker_in(1, "o", 100).await;
    let (gate, log) = retention_gate(false);

    let options = ObjectOptions { delete_marker: true, eval_retention_bypass_fn: Some(gate), ..delete_of(&marker.version_id) };
    let _ = cluster.delete("o", options).await;

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].failure, Failure::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_versioning_the_gate_judges_the_null_version_even_when_another_version_is_the_latest() {
    let cluster = Cluster::start("cons-gate-null", 2).await;
    let null = cluster.put_null(0, "o", 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);

    cluster.delete("o", ObjectOptions { version_suspended: true, check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() }).await.expect("the delete");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].failure, Failure::Absent);
    assert_eq!(log[0].info.mod_time, null.mod_time, "the null version, not the newer version of the other pool");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_versioning_a_gate_finds_no_null_version_when_the_object_only_has_other_versions() {
    let cluster = Cluster::start("cons-gate-no-null", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);

    let options = ObjectOptions { version_suspended: true, check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() };
    cluster.delete("o", options).await.expect("a marker is added");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].failure, Failure::NotFound);
    assert_eq!(log[0].info.version_id, V2, "the latest version stands in for the missing null version");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_versioning_a_gate_is_handed_a_null_marker_as_a_version_that_is_not_found() {
    let cluster = Cluster::start("cons-gate-null-marker", 2).await;
    cluster.put_null(1, "o", 300).await;
    let marker = cluster.null_marker_in(1, "o", 200).await;
    assert!(marker.delete_marker);
    cluster.put_version(0, "o", V1, 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);

    let options = ObjectOptions { version_suspended: true, check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() };
    cluster.delete("o", options).await.expect("the delete");

    let log = log.lock().clone();
    assert_eq!(log.len(), 1);
    assert!(log[0].info.delete_marker, "the null marker, not the newer version of the other pool");
    assert_eq!(log[0].failure, Failure::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_overwrite_of_a_locked_object_is_refused_in_every_pool_that_holds_it() {
    let cluster = Cluster::start("cons-locked", 2).await;
    for (pool, age) in [(0, 300), (1, 100)] {
        cluster.put_in(pool, "o", b"protected data", ObjectOptions { m_time: Cluster::ago(age), user_defined: compliance_lock(), ..Default::default() }).await;
    }

    let error = cluster.delete("o", ObjectOptions { refuse_locked_overwrite: true, ..Default::default() }).await.expect_err("the lock holds");

    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some(), "{error:#}");
    assert!(cluster.holds(0, "o", "").await && cluster.holds(1, "o", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_overwrite_of_an_object_without_a_lock_goes_through_and_a_gate_that_accepts_takes_the_lock_over() {
    let cluster = Cluster::start("cons-unlocked", 2).await;
    cluster.put_null(0, "plain", 300).await;
    cluster.put_null(1, "plain", 100).await;
    cluster.delete("plain", ObjectOptions { refuse_locked_overwrite: true, ..Default::default() }).await.expect("nothing protects the object");
    assert!(!cluster.holds(0, "plain", "").await && !cluster.holds(1, "plain", "").await);

    // The gate decides for the handler that set it: its acceptance is not checked again against the lock.
    for (pool, age) in [(0, 300), (1, 100)] {
        cluster.put_in(pool, "locked", b"protected data", ObjectOptions { m_time: Cluster::ago(age), user_defined: compliance_lock(), ..Default::default() }).await;
    }
    let (gate, log) = retention_gate(false);
    cluster.delete("locked", ObjectOptions { refuse_locked_overwrite: true, eval_retention_bypass_fn: Some(gate), ..Default::default() }).await.expect("the gate accepted");
    assert_eq!(log.lock().len(), 1);
    assert!(!cluster.holds(0, "locked", "").await && !cluster.holds(1, "locked", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_of_the_metadata_callback_fails_the_delete_before_anything_is_removed() {
    let cluster = Cluster::start("cons-metadata-error", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (callback, log) = metadata_gate(ReplicateDecision::default(), Some("the evaluation failed"));

    let error = cluster.delete("o", ObjectOptions { eval_metadata_fn: Some(callback), ..delete_of(V1) }).await.expect_err("the callback fails");

    assert!(error.to_string().contains("the evaluation failed"), "{error:#}");
    assert_eq!(log.lock().len(), 1);
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(1, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusing_gate_comes_before_the_metadata_callback() {
    let cluster = Cluster::start("cons-gate-first", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    let (gate, _) = retention_gate(true);
    let (callback, log) = metadata_gate(ReplicateDecision::default(), None);

    cluster.delete("o", ObjectOptions { eval_retention_bypass_fn: Some(gate), eval_metadata_fn: Some(callback), ..delete_of(V1) }).await.expect_err("refused");

    assert!(log.lock().is_empty(), "the metadata callback never ran");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replication_decision_of_the_metadata_callback_travels_with_the_marker_a_delete_adds() {
    let cluster = Cluster::start("cons-metadata-replicates", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 100).await;
    let (callback, log) = metadata_gate(replication_to("arn:target:one"), None);
    let (check, _) = precondition(false);

    let deleted = cluster.delete("o", ObjectOptions { versioned: true, check_precond_fn: Some(check), eval_metadata_fn: Some(callback), ..Default::default() }).await.expect("the delete");

    assert_eq!(log.lock().len(), 1, "once for all pools");
    assert!(deleted.delete_marker);
    assert!(deleted.replication_decision.contains("arn:target:one"), "{}", deleted.replication_decision);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_callback_without_a_decision_leaves_the_replication_of_the_delete_alone() {
    let cluster = Cluster::start("cons-metadata-quiet", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (callback, log) = metadata_gate(ReplicateDecision::default(), None);

    let deleted = cluster.delete("o", ObjectOptions { eval_metadata_fn: Some(callback), ..delete_of(V1) }).await.expect("the delete");

    assert_eq!(log.lock().len(), 1);
    assert!(deleted.replication_decision.is_empty());
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}
