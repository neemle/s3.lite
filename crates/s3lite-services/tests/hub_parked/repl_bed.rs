//! What the replication tests of the crate share: a versioned source bucket on the server of the object pool tests, a scripted
//! remote S3 endpoint as its replication target, and a rule that replicates everything to it. The calls under test are made
//! directly, so their answers are read back and not waited for.
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use s3lite_types::reloc::replication::ReplicationState;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_service_core::cmd::{BucketConfigUpdates, ObjectDeleter};
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationStatsUpdates,
};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_replication::{ActiveWorkerStatUpdate, BucketTargetSys, ReplicationStateSlots};
use s3lite_replication::bucket_replication::{
    DeleteCheck, DeletedObjectReplicationInfo, check_replicate_delete, replicate_delete,
};
use s3lite_replication::bucket_replication_utils::ReplicatedInfos;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::locking::NetLocker;
use super::fixture::TestServer;
use s3lite_services::admin_types;
use s3lite_notify::internal::event::target;
use s3lite_services::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};
use std::sync::Arc;

#[path = "../it/remote_s3.rs"]
#[allow(dead_code)]
pub(crate) mod remote_s3;

use remote_s3::RemoteS3;

pub(crate) const SOURCE: &str = "src";
pub(crate) const TARGET: &str = "dst";

const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

/// The configuration that replicates everything of the bucket to the target of the ARN.
pub(crate) fn replication_config(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Role>{arn}</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"
    )
}

/// A source bucket with versioning, one replication target at the remote endpoint and a rule that replicates everything.
pub(crate) struct Replication {
    pub server: TestServer,
    pub remote: RemoteS3,
    pub arn: String,
}

impl Replication {
    pub async fn start(tag: &str) -> Replication {
        Replication::start_with(tag, |_| {}).await
    }

    /// The same, with the target changed by `adjust` before it is set.
    pub(crate) async fn start_with(tag: &str, adjust: impl FnOnce(&mut admin_types::BucketTarget)) -> Replication {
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
        adjust(&mut target);
        let targets = server.app.repl.targets();
        let (arn, _) = targets.get_remote_arn(SOURCE, Some(&target), "deployment");
        target.arn = arn.clone();
        targets.set_target(&ctx, SOURCE, &target, false).await.expect("the remote bucket is reachable and versioned");
        metadata.update(&ctx, SOURCE, "replication.xml", replication_config(&arn).into_bytes()).await.expect("replication config");
        Replication { server, remote, arn }
    }

    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.server.objects()
    }

    pub fn targets(&self) -> Arc<BucketTargetSys> {
        self.server.app.repl.targets()
    }

    /// The requests the remote has seen, as `METHOD target`.
    pub fn requests(&self) -> Vec<String> {
        self.remote.fake.requests().iter().map(|request| format!("{} {}", request.method, request.target)).collect()
    }

    /// The requests of the method the remote has seen.
    pub(crate) fn requests_of(&self, method: &str) -> Vec<String> {
        self.requests().into_iter().filter(|request| request.starts_with(method)).collect()
    }

    /// Stores a new version of an object of the source.
    pub async fn put(&self, object: &str, data: &[u8]) -> ObjectInfo {
        self.server.put_object_with(SOURCE, object, data, ObjectOptions { versioned: true, ..Default::default() }).await
    }

    /// The delete of an object of the source as the delete handler hands it to the replication: the delete marker a delete
    /// request leaves (no version; the object gets a version first), or the purge of the version.
    pub(crate) async fn deletion(&self, object: &str, version_id: &str) -> DeletedObjectReplicationInfo {
        let ctx = Ctx::background();
        if version_id.is_empty() {
            self.put(object, b"data").await;
        }
        let options = ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() };
        let version = ObjectLayer::delete_object(&*self.objects(), &ctx, SOURCE, object, options.clone()).await.expect("delete");
        let request = ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string(), ..Default::default() }, ..Default::default() };
        let decision = check_replicate_delete(self.server.app, &ctx, &DeleteCheck { bucket: SOURCE, request: &request, version: &version, options: &options, lookup_error: None }).await;
        assert!(decision.replicate_any(), "the rule selects the delete of {object}");
        let purge = !version_id.is_empty();
        let replication_state = ReplicationState { replicate_decision_str: decision.string(), version_purge_status_internal: if purge { format!("{}=PENDING;", self.arn) } else { String::new() }, ..Default::default() };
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
            op_type: replication::DELETE_REPLICATION_TYPE,
            ..Default::default()
        }
    }

    /// The replication status the source records for the newest version of an object.
    pub async fn status_of(&self, object: &str) -> String {
        let info = ObjectLayer::get_object_info(&*self.objects(), &Ctx::background(), SOURCE, object, ObjectOptions::default()).await.expect("object info");
        info.replication_status_internal.split_once('=').map(|(_, status)| status.trim_end_matches(';').to_string()).unwrap_or_default()
    }

    /// Waits until the source records the status for the object (at most twenty seconds).
    pub(crate) async fn wait_for_status(&self, object: &str, wanted: &str) {
        for _ in 0..400 {
            if self.status_of(object).await == wanted {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the replication status of {object} is {}, not {wanted}", self.status_of(object).await);
    }

    /// The call the replication pool makes for a queued delete.
    pub(crate) async fn replicate_delete(&self, deletion: DeletedObjectReplicationInfo) -> ReplicatedInfos {
        replicate_delete(self.server.app, &Ctx::background(), deletion, self.objects()).await
    }
}
