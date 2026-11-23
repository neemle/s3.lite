use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3, compliance_lock, payload, precondition};
use crate::warm::register_tier;
use s3lite_services::admin_types::HealOpts;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CopySpec, ObjectOptions, ObjectRef, TransitionOptions};
use s3lite_services::cmd::PoolDecommissionInfo;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::{
    InsufficientWriteQuorum, ObjectInfo, ObjectLocked, ObjectNameInvalid, ObjectNotFound,
    PreConditionFailed, VersionNotFound, is_data_movement_over_write_err,
};
use s3lite_types::reloc::erasure::HealthOptions;
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use std::collections::HashMap;
use std::sync::Arc;
use crate::pool_ops::object_copy::{batch, named, spec_of};

#[tokio::test(flavor = "multi_thread")]
async fn an_unversioned_delete_that_meets_a_copy_that_cannot_be_read_fails_and_deletes_nothing() {
    let cluster = Cluster::start_unversioned("pg-delete-copy-unreadable", 2).await;
    cluster.put_null(0, "o", 200).await;
    cluster.put_null(1, "o", 100).await;
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
    }

    let refused = cluster.delete("o", ObjectOptions::default()).await.expect_err("a copy cannot be read");

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&refused).is_some(), "{refused:#}");
    cluster.faults.clear();
    assert!(cluster.has_entry(0, "o") && cluster.has_entry(1, "o"), "no copy is deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_reconciles_a_replica_retires_the_older_copy_of_its_destination_in_the_other_pool() {
    let cluster = Cluster::start_unversioned("pg-copy-retires", 2).await;
    cluster.put_in(0, "source", &payload(300), ObjectOptions::default()).await;
    cluster.put_null(0, "target", 300).await;
    cluster.put_null(1, "target", 100).await;
    let mut spec = spec_of(&cluster, "source", "target", (ObjectOptions::default(), ObjectOptions { replica_lock_reconcile: true, ..Default::default() }), false).await;
    // another owner of the reader makes the copy of the data private
    let keep = spec.src_info.put_obj_reader.clone();
    spec.src_info.user_defined.insert("x-amz-meta-from".to_string(), "source".to_string());

    cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    drop(keep);
    assert_eq!(usize::from(cluster.has_entry(0, "target")) + usize::from(cluster.has_entry(1, "target")), 1, "the destination is kept in one pool");
    assert_eq!(cluster.info("target", "").await.expect("target").size, 300);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plan_of_an_in_place_copy_of_an_object_that_does_not_exist_is_an_error() {
    let cluster = Cluster::start("pg-copy-plan-absent", 2).await;
    let version = ObjectOptions { version_id: V1.to_string(), versioned: true, ..Default::default() };
    let spec = CopySpec { src_bucket: BUCKET, src_object: "ghost", dst_bucket: BUCKET, dst_object: "ghost", src_info: ObjectInfo { metadata_only: true, ..Default::default() }, src_opts: version.clone(), dst_opts: version };

    let absent = cluster.objects().prepare_copy_object(&Ctx::background(), spec).await.expect_err("no object");

    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&absent).is_some() || s3lite_errkit::find::<_, VersionNotFound>(&absent).is_some(), "{absent:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_expiry_of_a_version_that_the_rule_does_not_expire_yet_is_refused() {
    let cluster = Cluster::start("pg-batch-expiry-refused", 2).await;
    cluster.set_lifecycle(&crate::fixture::expire_noncurrent_after_a_day("rule")).await;
    cluster.put_version(0, "o", V1, 20).await;
    cluster.put_version(0, "o", V2, 10).await;
    let options = ObjectOptions { versioned: true, expiration: s3lite_ports::cmd::ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };

    let (_, errs) = batch(&cluster, vec![named("o", V1)], options).await;

    assert!(errs[0].is_some(), "the version became noncurrent seconds ago: {errs:?}");
    assert!(cluster.holds(0, "o", V1).await, "nothing is deleted");
}
