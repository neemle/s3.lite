//! A second server of the test process behind a loopback listener: the target of bucket replication and the remote of a tier. The
//! source is a gateway of its own whose replication workers and proxy calls reach the target over HTTP, signed with the root
//! credentials of the target.
use super::gateway::{ROOT_ACCESS, ROOT_SECRET};
use super::{Gateway, Req, Setup};
use http::StatusCode;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use std::time::Duration;

/// How long a test waits for the asynchronous replication of the source to show on the target. The wait ends the moment the
/// condition holds, so only a failing test pays the whole limit. It is a wall-clock limit: a count of polls is no bound in time,
/// because under the load of a full workspace run one poll takes far longer than its sleep.
const WAIT_LIMIT: Duration = Duration::from_secs(120);

const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";

/// A server that other servers talk to.
pub(crate) struct Remote {
    pub gateway: &'static Gateway,
    /// `host:port` of its listener.
    pub endpoint: String,
}

impl Remote {
    pub(crate) async fn start(setup: Setup) -> Remote {
        let gateway: &'static Gateway = Box::leak(Box::new(Gateway::start(setup).await));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
        let endpoint = listener.local_addr().expect("the address").to_string();
        // the liveness probe of a replication target is answered where the other surfaces of a server are (not in this crate)
        let app = axum::Router::new().route("/s3lite/health/live", axum::routing::get(|| async { StatusCode::OK })).fallback_service(gateway.stack.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Remote { gateway, endpoint }
    }

    /// A bucket of the remote (versioned when asked).
    pub(crate) async fn bucket(&self, stem: &str, versioned: bool) -> String {
        let name = self.gateway.bucket_name(stem);
        assert_eq!(Req::put(&name).send(self.gateway).await.status, StatusCode::OK);
        if versioned {
            let on = Req::put(&name).query("versioning", "").body(VERSIONING_ON).send(self.gateway).await;
            assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
        }
        name
    }
}

/// The document of a bucket replication rule that replicates everything to the target of the ARN.
pub(crate) fn replication_document(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration><Role>{arn}</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"
    )
}

/// A versioned source bucket that replicates to a versioned bucket of a remote server.
pub(crate) struct Pair {
    pub source: &'static Gateway,
    pub remote: Remote,
    pub bucket: String,
    pub target_bucket: String,
    pub arn: String,
}

impl Pair {
    pub(crate) async fn start(stem: &str) -> Pair {
        Pair::start_with(stem, |_| {}).await
    }

    /// The same with the target adjusted before it is set.
    pub(crate) async fn start_with(stem: &str, adjust: impl FnOnce(&mut admin_types::BucketTarget)) -> Pair {
        let source: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup::bare()).await));
        let remote = Remote::start(Setup { faulty: true, ..Setup::bare() }).await;
        let bucket = source.bucket_name(stem);
        assert_eq!(Req::put(&bucket).send(source).await.status, StatusCode::OK);
        let on = Req::put(&bucket).query("versioning", "").body(VERSIONING_ON).send(source).await;
        assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
        let target_bucket = remote.bucket(stem, true).await;
        let mut target = admin_types::BucketTarget {
            source_bucket: bucket.clone(),
            endpoint: remote.endpoint.clone(),
            credentials: admin_types::Credentials { access_key: ROOT_ACCESS.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() },
            target_bucket: target_bucket.clone(),
            secure: false,
            type_: admin_types::REPLICATION_SERVICE,
            region: "us-east-1".to_string(),
            ..Default::default()
        };
        adjust(&mut target);
        let targets = source.state.repl.bucket_target_sys.svc_arc().expect("bucket target system");
        let (arn, _) = targets.get_remote_arn(&bucket, Some(&target), "deployment");
        target.arn = arn.clone();
        targets.set_target(&Ctx::background(), &bucket, &target, false).await.expect("the remote bucket is reachable and versioned");
        let put = Req::put(&bucket).query("replication", "").body(replication_document(&arn)).send(source).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        Pair { source, remote, bucket, target_bucket, arn }
    }

    /// The path of an object of the source.
    pub(crate) fn key(&self, object: &str) -> String {
        format!("{}/{object}", self.bucket)
    }

    /// The path of an object of the target bucket.
    pub(crate) fn remote_key(&self, object: &str) -> String {
        format!("{}/{object}", self.target_bucket)
    }

    /// Waits until the source says the replication status of the object is `wanted` (at most twenty seconds).
    pub(crate) async fn wait_for_status(&self, object: &str, wanted: &str) {
        let mut last = String::new();
        let deadline = std::time::Instant::now() + WAIT_LIMIT;
        while std::time::Instant::now() < deadline {
            last = Req::head(&self.key(object)).send(self.source).await.header("x-amz-replication-status").to_string();
            if last == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let head = Req::head(&self.key(object)).send(self.source).await;
        let on_target = Req::head(&self.remote_key(object)).send(self.remote.gateway).await;
        panic!("the replication status of {object} is {last:?}, not {wanted:?}: {:?}; the target answers {}", head.headers, on_target.status);
    }

    /// Waits until the object of the target bucket is read with this status (a version is named with `version`).
    pub(crate) async fn wait_for_remote(&self, object: &str, version: &str, wanted: StatusCode) {
        eventually(&format!("{object} {version} answers {wanted} on the target"), || async {
            let mut request = Req::head(&self.remote_key(object));
            if !version.is_empty() {
                request = request.query("versionId", version);
            }
            request.send(self.remote.gateway).await.status == wanted
        })
        .await;
    }
}

/// A tier of the source gateway that stores in a bucket of the remote.
pub(crate) struct Tier {
    pub source: &'static Gateway,
    pub remote: Remote,
    pub name: &'static str,
    /// The bucket of the remote that holds the data.
    pub bucket: String,
}

impl Tier {
    /// A gateway with the tier `COLD` that keeps its objects in a bucket of a second server.
    pub(crate) async fn start() -> Tier {
        Tier::start_on(Box::leak(Box::new(Gateway::start(Setup::bare()).await))).await
    }

    /// The same for a gateway that is already running.
    pub(crate) async fn start_on(source: &'static Gateway) -> Tier {
        let remote = Remote::start(Setup::bare()).await;
        let bucket = remote.bucket("cold", false).await;
        let tier = admin_types::TierConfig {
            version: admin_types::TIER_CONFIG_VER.to_string(),
            type_: admin_types::S3,
            name: "COLD".to_string(),
            s3: Some(admin_types::TierS3 {
                name: "COLD".to_string(),
                endpoint: format!("http://{}", remote.endpoint),
                access_key: ROOT_ACCESS.to_string(),
                secret_key: ROOT_SECRET.to_string(),
                bucket: bucket.clone(),
                prefix: "tier".to_string(),
                region: "us-east-1".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let tiers = source.state.tiers.tier_config_mgr.read().clone().expect("tier config manager");
        tiers.add_entry(&Ctx::background(), tier, false).await.expect("the tier");
        Tier { source, remote, name: "COLD", bucket }
    }

    /// How many objects the tier holds.
    pub(crate) async fn stored(&self) -> usize {
        let listed = Req::get(&self.bucket).query("list-type", "2").send(self.remote.gateway).await;
        listed.text().matches("<Key>").count()
    }

    /// Moves the data of a stored object to the tier.
    pub(crate) async fn transition(&self, bucket: &str, key: &str) {
        let objects = self.source.state.infra.object_layer().expect("object layer");
        let info = s3lite_ports::ports::object::ObjectLayer::get_object_info(&*objects, &Ctx::background(), bucket, key, Default::default()).await.expect("the object");
        let options = s3lite_ports::cmd::ObjectOptions {
            m_time: info.mod_time,
            transition: s3lite_ports::cmd::TransitionOptions { tier: self.name.to_string(), e_tag: info.e_tag.clone(), ..Default::default() },
            ..Default::default()
        };
        objects.transition_object(&Ctx::background(), bucket, key, options).await.expect("transition");
    }
}

/// Polls `condition` until it holds (at most twenty seconds).
pub(crate) async fn eventually<F, Fut>(what: &str, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    while std::time::Instant::now() < deadline {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}: still not so after {WAIT_LIMIT:?}");
}
