//! The remote targets of a bucket: adding, updating, listing and removing them, and what is checked about the remote bucket.
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::arn;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::{ActiveWorkerStatUpdate, BucketTargetSys, ReplicationStateSlots};
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationStatsUpdates,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE};
use s3lite_admin_types as admin_types;
use std::sync::Arc;

const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn system(replication: &Replication) -> Arc<BucketTargetSys> {
    replication.server.app.repl.targets()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_is_updated_in_place_and_a_second_one_for_the_same_endpoint_is_refused() {
    let replication = Replication::start("targets-update").await;
    let (sys, ctx) = (system(&replication), Ctx::background());
    let existing = sys.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);
    assert_eq!(existing.target_bucket, "dst");
    assert!(sys.get_remote_bucket_target_by_arn(&ctx, SOURCE, "arn:minio:replication::none:dst").arn.is_empty(), "an ARN nobody knows");

    // the ARN of a remote that is registered is found again; another bucket of it, or an invalid type, has none
    let (arn, known) = sys.get_remote_arn(SOURCE, Some(&existing), "deployment");
    assert!(known && arn == replication.arn);
    let (fresh, known) = sys.get_remote_arn(SOURCE, Some(&admin_types::BucketTarget { target_bucket: "another".to_string(), ..existing.clone() }), "deployment");
    assert!(!known && fresh.contains("deployment") && fresh.contains("another"), "{fresh}");
    assert_eq!(sys.get_remote_arn(SOURCE, None, "deployment"), (String::new(), false));
    assert_eq!(sys.get_remote_arn(SOURCE, Some(&admin_types::BucketTarget { type_: Default::default(), target_bucket: "x".to_string(), ..existing.clone() }), "d"), (String::new(), false));

    let mut changed = existing.clone();
    changed.bandwidth_limit = 1_000_000;
    sys.set_target(&ctx, SOURCE, &changed, true).await.expect("update the limit");
    assert_eq!(sys.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn).bandwidth_limit, 1_000_000);
    changed.bandwidth_limit = 0;
    sys.set_target(&ctx, SOURCE, &changed, true).await.expect("remove the limit");

    assert!(sys.set_target(&ctx, SOURCE, &existing, false).await.is_err(), "the same ARN is not added twice");
    let same_endpoint = admin_types::BucketTarget { arn: fresh, ..existing.clone() };
    assert!(sys.set_target(&ctx, SOURCE, &same_endpoint, false).await.is_err(), "the endpoint of another target");
    let invalid_type = admin_types::BucketTarget { type_: Default::default(), ..existing.clone() };
    assert!(sys.set_target(&ctx, SOURCE, &invalid_type, false).await.is_err());
    let unreachable = admin_types::BucketTarget { endpoint: "127.0.0.1:1".to_string(), ..existing.clone() };
    assert!(sys.set_target(&ctx, SOURCE, &unreachable, true).await.is_err(), "nobody answers at the endpoint");

    assert_eq!(sys.list_targets(&ctx, SOURCE, "").len(), 1);
    assert_eq!(sys.list_targets(&ctx, "", "replication").len(), 1);
    assert!(sys.list_targets(&ctx, SOURCE, "ilm").is_empty(), "no target of that type");
    assert!(sys.list_targets(&ctx, "no-such-bucket", "").is_empty());
    assert!(sys.list_bucket_targets(&ctx, "no-such-bucket").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_bucket_that_is_missing_unversioned_or_down_cannot_be_a_target() {
    let replication = Replication::start("targets-remote").await;
    let (sys, ctx) = (system(&replication), Ctx::background());
    let existing = sys.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);

    replication.remote.state.lock().bucket_exists = false;
    assert!(sys.set_target(&ctx, SOURCE, &existing, true).await.is_err(), "the bucket does not exist");
    replication.remote.state.lock().bucket_exists = true;
    replication.remote.state.lock().versioning_enabled = false;
    assert!(sys.set_target(&ctx, SOURCE, &existing, true).await.is_err(), "the bucket is not versioned");
    replication.remote.state.lock().versioning_enabled = true;
    replication.remote.state.lock().health_status = 503;
    assert!(sys.set_target(&ctx, SOURCE, &existing, true).await.is_err(), "the server is not alive");
    replication.remote.state.lock().health_status = 200;
    sys.set_target(&ctx, SOURCE, &existing, true).await.expect("the remote is fine again");

    // a source bucket that is not versioned cannot replicate
    replication.server.make_bucket("unversioned").await;
    let for_unversioned = admin_types::BucketTarget { source_bucket: "unversioned".to_string(), arn: String::new(), ..existing };
    let (arn, _) = sys.get_remote_arn("unversioned", Some(&for_unversioned), "deployment");
    assert!(sys.set_target(&ctx, "unversioned", &admin_types::BucketTarget { arn, ..for_unversioned }, false).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_is_removed_unless_the_replication_configuration_still_uses_it() {
    let replication = Replication::start("targets-remove").await;
    let (sys, ctx) = (system(&replication), Ctx::background());
    assert!(sys.remove_target(&ctx, SOURCE, "").await.is_err(), "no ARN");
    assert!(sys.remove_target(&ctx, SOURCE, "garbage").await.is_err(), "an ARN that is none");
    assert!(sys.remove_target(&ctx, SOURCE, "arn:minio:replication::unknown:dst").await.is_err(), "a target nobody has");
    assert!(sys.remove_target(&ctx, SOURCE, &replication.arn).await.is_err(), "the rule of the replication configuration names it");
    assert_eq!(sys.list_targets(&ctx, SOURCE, "").len(), 1);

    // another bucket with a target of its own that no rule names
    let second = "second";
    replication.server.make_bucket(second).await;
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    metadata.update(&ctx, second, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.unwrap();
    let existing = sys.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);
    let mut target = admin_types::BucketTarget { source_bucket: second.to_string(), arn: String::new(), ..existing };
    target.arn = sys.get_remote_arn(second, Some(&target), "deployment").0;
    sys.set_target(&ctx, second, &target, false).await.expect("a target of the second bucket");
    assert!(sys.get_remote_target_client(second, &target.arn).is_some());
    sys.remove_target(&ctx, second, &target.arn).await.expect("remove");
    assert!(sys.remove_target(&ctx, second, &target.arn).await.is_err(), "it is gone");
    assert!(sys.get_remote_target_client(second, &target.arn).is_none(), "a client nobody registered is looked for in the metadata of the bucket");

    sys.set_target(&ctx, second, &target, false).await.expect("again");
    sys.update_all_targets(second, None);
    assert!(sys.list_bucket_targets(&ctx, second).is_err(), "all targets of the bucket were dropped");
    sys.delete(second);
    sys.delete(second);
}
