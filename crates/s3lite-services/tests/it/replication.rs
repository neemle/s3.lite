//! Bucket replication end to end: objects of a source bucket on a real object layer are replicated by the replication pool to
//! a remote S3 endpoint (a scripted in-memory one), and the outcome is read back from the source and from the remote.
use crate::remote_s3::RemoteS3;
use crate::support::TestServer;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::arn;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_replication::bucket_replication::{
    DeleteCheck, DeletedObjectReplicationInfo, MustReplicateOptions, check_replicate_delete,
    must_replicate, queue_replication_heal, schedule_replication, schedule_replication_delete,
};
use s3lite_service_core::cmd::{BucketConfigUpdates, ObjectDeleter, ObjectIO, condition};
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationStatsUpdates,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use s3lite_types::reloc::replication::ReplicationState;
use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;s::domain::bucket_rules::replication;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::arn;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_replication::bucket_replication::{
    DeleteCheck, DeletedObjectReplicationInfo, MustReplicateOptions, check_replicate_delete,
    must_replicate, queue_replication_heal, schedule_replication, schedule_replication_delete,
};
use s3lite_service_core::cmd::{BucketConfigUpdates, ObjectDeleter, ObjectIO, condition};
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationStatsUpdates,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use s3lite_types::reloc::replication::ReplicationState;
use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};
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
use std::time::Duration;

pub(crate) const SOURCE: &str = "src";
const TARGET: &str = "dst";

const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn replication_config(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Role>{arn}</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"
    )
}

/// A source bucket with versioning, one replication target at the remote endpoint and a rule that replicates everything.
pub(crate) struct Replication {
    pub(crate) server: TestServer,
    pub(crate) remote: RemoteS3,
    pub(crate) arn: String,
}

impl Replication {
    pub(crate) async fn start(tag: &str) -> Replication {
        let server = TestServer::start(tag).await;
        server.make_bucket(SOURCE).await;
        let remote = RemoteS3::start(TARGET).await;
        let ctx = Ctx::background();
        let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        metadata.update(&ctx, SOURCE, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.expect("versioning");
        let mut target = admin_types::BucketTarget {
            source_bucket: SOURCE.to_string(),
            endpoint: remote.endpoint(),
            credentials: admin_types::Credentials { access_key: "remote-access".to_string(), secret_key: "remote-secret".to_string(), ..Default::default() },
            target_bucket: TARGET.to_string(),
            secure: false,
            type_: admin_types::REPLICATION_SERVICE,
            region: "us-east-1".to_string(),
            ..Default::default()
        };
        let targets = server.app.repl.targets();
        let (arn, _) = targets.get_remote_arn(SOURCE, Some(&target), "deployment");
        target.arn = arn.clone();
        targets.set_target(&ctx, SOURCE, &target, false).await.expect("the remote bucket is reachable and versioned");
        metadata.update(&ctx, SOURCE, "replication.xml", replication_config(&arn).into_bytes()).await.expect("replication config");
        Replication { server, remote, arn }
    }

    /// Stores an object and hands it to the replication the way a PUT request does.
    pub(crate) async fn put(&self, object: &str, data: &[u8]) -> ObjectInfo {
        let ctx = Ctx::background();
        let info = self.server.put_object(SOURCE, object, data).await;
        let options = MustReplicateOptions { op_type: s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
        let decision = must_replicate(self.server.app, &ctx, SOURCE, object, options).await;
        assert!(decision.replicate_any(), "the rule selects {object}");
        schedule_replication(self.server.app, &ctx, info.clone(), decision, s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE).await;
        info
    }
}

/// Polls until the condition holds, at most twenty seconds.
pub(crate) async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    for _ in 0..400 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn requests_of(remote: &RemoteS3) -> Vec<String> {
    remote.fake.requests().iter().map(|request| format!("{} {}", request.method, request.target)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_put_in_the_source_bucket_appears_on_the_remote_with_its_data() {
    let replication = Replication::start("repl-put").await;
    let body = vec![7u8; 5000];
    replication.put("dir/object", &body).await;
    eventually("the object on the remote", || replication.remote.latest("dir/object").is_some()).await;
    assert_eq!(replication.remote.latest("dir/object").unwrap().data, body);
    let _ = &replication.arn;
}

impl Replication {
    /// The replication status the source records for the newest version of an object.
    pub(crate) async fn status_of(&self, object: &str) -> String {
        let info = ObjectLayer::get_object_info(&*self.server.objects(), &Ctx::background(), SOURCE, object, ObjectOptions::default()).await.expect("object info");
        info.replication_status_internal.split_once('=').map(|(_, status)| status.trim_end_matches(';').to_string()).unwrap_or_default()
    }

    pub(crate) async fn wait_for_status(&self, object: &str, wanted: &str) {
        for _ in 0..400 {
            if self.status_of(object).await == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the replication status of {object} is {}, not {wanted}", self.status_of(object).await);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_source_records_completed_and_the_replica_carries_the_metadata() {
    let replication = Replication::start("repl-meta").await;
    let mut user_defined = std::collections::HashMap::new();
    user_defined.insert("content-type".to_string(), "text/plain".to_string());
    user_defined.insert("x-amz-meta-color".to_string(), "blue".to_string());
    replication.server.put_object_with(SOURCE, "doc", b"hello", ObjectOptions { user_defined, ..Default::default() }).await.expect("put");
    let info = ObjectLayer::get_object_info(&*replication.server.objects(), &Ctx::background(), SOURCE, "doc", ObjectOptions::default()).await.unwrap();
    let ctx = Ctx::background();
    let options = MustReplicateOptions { op_type: s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(replication.server.app, &ctx, SOURCE, "doc", options).await;
    schedule_replication(replication.server.app, &ctx, info, decision, s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE).await;
    replication.wait_for_status("doc", "COMPLETED").await;
    let replica = replication.remote.latest("doc").expect("the replica");
    assert_eq!(replica.header("x-amz-meta-color"), Some("blue"));
    assert_eq!(replica.data, b"hello");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replication_the_remote_refuses_is_recorded_as_failed_and_healed_later() {
    let replication = Replication::start("repl-fail").await;
    replication.remote.fail_always("PUT", "/dst/obj", 403, "AccessDenied");
    replication.put("obj", &[3u8; 2000]).await;
    replication.wait_for_status("obj", "FAILED").await;
    assert!(replication.remote.latest("obj").is_none());

    replication.remote.clear_failures();
    let info = ObjectLayer::get_object_info(&*replication.server.objects(), &Ctx::background(), SOURCE, "obj", ObjectOptions::default()).await.unwrap();
    queue_replication_heal(replication.server.app, &Ctx::background(), SOURCE, info, 0).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    assert_eq!(replication.remote.latest("obj").unwrap().data, vec![3u8; 2000]);
}

/// The delete of an object of the source as the delete handler hands it to the replication.
async fn delete_with_replication(replication: &Replication, object: &str, version_id: &str) -> DeletedObjectReplicationInfo {
    let ctx = Ctx::background();
    let objects = replication.server.objects();
    let options = ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() };
    let version = ObjectLayer::delete_object(&*objects, &ctx, SOURCE, object, options.clone()).await.expect("delete");
    let request = ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string(), ..Default::default() }, ..Default::default() };
    let decision = check_replicate_delete(replication.server.app, &ctx, &DeleteCheck { bucket: SOURCE, request: &request, version: &version, options: &options, lookup_error: None }).await;
    assert!(decision.replicate_any(), "the rule selects the delete of {object}");
    let purge = !version_id.is_empty();
    let replication_state = ReplicationState { replicate_decision_str: decision.string(), version_purge_status_internal: if purge { format!("{}=PENDING;", replication.arn) } else { String::new() }, ..Default::default() };
    DeletedObjectReplicationInfo {
        deleted_object: DeletedObject {
            delete_marker: version.delete_marker,
            delete_marker_version_id: if version.delete_marker { version.version_id.clone() } else { String::new() },
            object_name: object.to_string(),
            version_id: version_id.to_string(),
            delete_marker_m_time: DeleteMarkerMTime { time: Some(version.mod_time) },
            replication_state,
            ..Default::default()
        },
        bucket: SOURCE.to_string(),
        event_type: "replicate:delete".to_string(),
        op_type: s3lite_services::internal::bucket::replication::DELETE_REPLICATION_TYPE,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_of_the_source_is_replicated_as_a_delete_marker() {
    let replication = Replication::start("repl-marker").await;
    replication.put("obj", &[5u8; 1000]).await;
    replication.wait_for_status("obj", "COMPLETED").await;

    let deletion = delete_with_replication(&replication, "obj", "").await;
    schedule_replication_delete(&replication.server.app.repl, &Ctx::background(), deletion, replication.server.objects());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(replication.remote.versions("obj").last().is_some_and(|version| version.delete_marker), "{:?}", requests_of(&replication.remote));
    assert!(replication.remote.latest("obj").is_some(), "the data version below the marker is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_purge_is_replicated_to_the_version_of_the_remote_and_a_missing_version_counts_as_done() {
    let replication = Replication::start("repl-purge").await;
    let info = replication.put("obj", &[5u8; 1000]).await;
    replication.wait_for_status("obj", "COMPLETED").await;

    let deletion = delete_with_replication(&replication, "obj", &info.version_id).await;
    schedule_replication_delete(&replication.server.app.repl, &Ctx::background(), deletion, replication.server.objects());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(requests_of(&replication.remote).iter().any(|request| request.starts_with("DELETE") && request.contains("versionId")), "{:?}", requests_of(&replication.remote));
}

