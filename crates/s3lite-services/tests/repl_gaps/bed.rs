//! What the tests of this binary share on top of the replication bed of `tests/it`: a source bucket with two targets, the
//! context and the head of a request, users, and the replication pool of a server.
use s3lite_ctx::Ctx;
use s3lite_iam::AuthPorts;
use s3lite_kernel::domain::kernel::arn;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::hubs::iam::{CredentialLookup, UserAdministration};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::{ActiveWorkerStatUpdate, BucketTargetSys, ReplicationStateSlots};
use s3lite_replication::bucket_replication::{MustReplicateOptions, ReplicationPool, must_replicate};
use s3lite_replication::replication_ports::ReplicationSlots;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationStatsUpdates,
};
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::ReplicateDecision;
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
use crate::remote_s3::RemoteS3;
use crate::replication::{Replication, SOURCE};
use crate::support::TestServer;
use s3lite_admin_types as admin_types;
use s3lite_services::internal::auth::Credentials;
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_services::internal::logger::{ReqInfo, set_req_info};
use std::sync::Arc;

pub const SECOND_BUCKET: &str = "dst2";

fn rule(id: &str, priority: u32, arn: &str) -> String {
    format!(
        "<Rule><ID>{id}</ID><Status>Enabled</Status><Priority>{priority}</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule>"
    )
}

/// The replication configuration that replicates everything to each of the targets, the first with the higher priority.
/// It has no legacy role: with one, the role is the only target of every rule.
pub fn rules_of(arns: &[&str]) -> String {
    let rules: String = arns.iter().enumerate().map(|(index, arn)| rule(&format!("rule-{index}"), index as u32 + 1, arn)).collect();
    format!("<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{rules}</ReplicationConfiguration>")
}

pub fn target_of(remote: &RemoteS3, bucket: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget {
        source_bucket: SOURCE.to_string(),
        endpoint: remote.endpoint(),
        credentials: admin_types::Credentials { access_key: "remote-access".to_string(), secret_key: "remote-secret".to_string(), ..Default::default() },
        target_bucket: bucket.to_string(),
        secure: false,
        type_: admin_types::REPLICATION_SERVICE,
        region: "us-east-1".to_string(),
        ..Default::default()
    }
}

/// A source bucket with two replication targets (`dst`, `dst2`) that both get everything.
pub struct Pair {
    pub base: Replication,
    pub second: RemoteS3,
}

impl Pair {
    pub async fn start(tag: &str) -> Pair {
        let base = Replication::start(tag).await;
        let second = RemoteS3::start(SECOND_BUCKET).await;
        let ctx = Ctx::background();
        let targets = target_system(&base.server);
        let mut target = target_of(&second, SECOND_BUCKET);
        let (second_arn, _) = targets.get_remote_arn(SOURCE, Some(&target), "deployment");
        target.arn = second_arn.clone();
        targets.set_target(&ctx, SOURCE, &target, false).await.expect("the second remote bucket is reachable and versioned");
        let metadata = base.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        metadata.update(&ctx, SOURCE, "replication.xml", rules_of(&[&base.arn, &second_arn]).into_bytes()).await.expect("replication config");
        Pair { base, second }
    }

    pub fn server(&self) -> &TestServer {
        &self.base.server
    }
}

pub fn target_system(server: &TestServer) -> Arc<BucketTargetSys> {
    server.app.repl.targets()
}

/// The replication pool the server started.
pub fn pool_of(server: &TestServer) -> Arc<ReplicationPool> {
    server.app.repl.pool_now().expect("the replication pool")
}

/// The context of a request of the given caller for an object of the source bucket.
pub fn request_ctx(cred: &Credentials, owner: bool, object: &str) -> Ctx {
    let info = ReqInfo::default();
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_bucket_name(SOURCE.to_string());
    info.set_object_name(object.to_string());
    set_req_info(&Ctx::background(), info)
}

pub fn root_credentials() -> Credentials {
    Credentials { access_key: "rootaccesskey".to_string(), secret_key: "rootsecretkey1234".to_string(), ..Default::default() }
}

/// The head of a request with no signature.
pub fn request_head(method: &str, target: &str) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::from_bytes(method.as_bytes()).unwrap(), &target.parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}

/// A user of the built-in IAM that no policy gives any right.
pub async fn user_without_rights(server: &TestServer, access_key: &str) -> Credentials {
    let ctx = Ctx::background();
    let iam_sys = server.app.iam.iam_sys.read().clone().expect("iam system");
    let request = s3lite_services::admin_types::AddOrUpdateUserReq { secret_key: "usersecretkey12345".to_string(), policy: String::new(), status: s3lite_services::admin_types::ACCOUNT_ENABLED };
    iam_sys.create_user(&ctx, access_key, request).await.expect("user");
    let (identity, found) = iam_sys.check_key(&ctx, access_key).await.expect("identity");
    assert!(found, "the user is stored");
    identity.credentials
}

/// What the replication of a put request is told of the object: the decision the rules make for it.
pub async fn decision_for(server: &TestServer, object: &str) -> ReplicateDecision {
    let options = MustReplicateOptions { op_type: bucket_replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(server.app, &Ctx::background(), SOURCE, object, options).await;
    assert!(decision.replicate_any(), "the rules select {object}");
    decision
}

/// The info of the newest version of an object of the source bucket.
pub async fn info_of(server: &TestServer, object: &str) -> ObjectInfo {
    ObjectLayer::get_object_info(&*server.objects(), &Ctx::background(), SOURCE, object, ObjectOptions::default()).await.expect("object info")
}
