use crate::fixture::{
    Cluster, Failure, V1, V2, compliance_lock, delete_of, metadata_gate, precondition,
    replication_to, retention_gate,
};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectLocked;
use s3lite_types::reloc::replication::ReplicateDecision;

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_cannot_be_read_when_the_null_version_is_judged_fails_the_delete_before_anything_is_removed() {
    use s3lite_testkit::drive_faults::{Op, Rule};
    let cluster = Cluster::start("cons-gate-null-unreadable", 2).await;
    cluster.put_null(0, "o", 300).await;
    cluster.put_null(1, "o", 100).await;
    let (gate, log) = retention_gate(false);
    let (check, _) = precondition(false);
    // The copies of the object are found by reading the whole entry, the null version is looked for by reading a version.
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
    }

    let options = ObjectOptions { check_precond_fn: Some(check), eval_retention_bypass_fn: Some(gate), ..Default::default() };
    cluster.delete("o", options).await.expect_err("the null version cannot be judged");

    assert!(log.lock().is_empty(), "the gate was never asked");
    cluster.faults.clear();
    assert!(cluster.holds(0, "o", "").await && cluster.holds(1, "o", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_callback_without_a_gate_still_refuses_to_overwrite_a_locked_object_before_it_runs() {
    let cluster = Cluster::start("cons-locked-without_a_gate_still_refuses", 2).await;
    for (pool, age) in [(0, 300), (1, 100)] {
        cluster.put_in(pool, "locked", b"protected data", ObjectOptions { m_time: Cluster::ago(age), user_defined: compliance_lock(), ..Default::default() }).await;
    }
    cluster.put_null(0, "plain", 300).await;
    cluster.put_null(1, "plain", 100).await;
    let (callback, log) = metadata_gate(ReplicateDecision::default(), None);

    let error = cluster.delete("locked", ObjectOptions { refuse_locked_overwrite: true, eval_metadata_fn: Some(callback.clone()), ..Default::default() }).await.expect_err("the lock holds");

    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some(), "{error:#}");
    assert!(log.lock().is_empty(), "refused before the callback");
    assert!(cluster.holds(0, "locked", "").await && cluster.holds(1, "locked", "").await);

    cluster.delete("plain", ObjectOptions { refuse_locked_overwrite: true, eval_metadata_fn: Some(callback), ..Default::default() }).await.expect("nothing protects the object");
    assert_eq!(log.lock().len(), 1);
    assert!(!cluster.holds(0, "plain", "").await && !cluster.holds(1, "plain", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_versioned_request_that_asks_to_refuse_locked_overwrites_still_adds_its_marker() {
    let cluster = Cluster::start("cons-whatever_the_request_is_versioned", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V2, 100).await;
    let (callback, log) = metadata_gate(ReplicateDecision::default(), None);
    let (check, _) = precondition(false);

    let options = ObjectOptions { versioned: true, refuse_locked_overwrite: true, check_precond_fn: Some(check), eval_metadata_fn: Some(callback), ..Default::default() };
    let deleted = cluster.delete("o", options).await.expect("a marker is added");

    assert!(deleted.delete_marker);
    assert_eq!(log.lock().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gate_that_accepts_an_addressed_version_of_a_request_that_is_not_versioned_lets_it_go() {
    let cluster = Cluster::start("cons-gate-addressed-unversioned", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 100).await;
    let (gate, log) = retention_gate(false);

    let options = ObjectOptions { version_id: V1.to_string(), eval_retention_bypass_fn: Some(gate), refuse_locked_overwrite: true, ..Default::default() };
    cluster.delete("o", options).await.expect("the delete");

    assert_eq!(log.lock().len(), 1);
    assert!(!cluster.holds(0, "o", V1).await && !cluster.holds(1, "o", V1).await);
}
