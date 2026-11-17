//! Items that the Go package keeps in handler files (`api_router`, `common_main`, `server_main`, the per-bucket-config
//! handlers, ...) but that the services need: relocated here so the services never depend on the inbound crate.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_time::Timestamp;
use crate::prelude::*;
use ::http::HeaderValue;
use base64::Engine as _;
use chrono::DateTime;
use chrono::NaiveDateTime;
use chrono::TimeZone;
use chrono::Utc;
use crate::madmin;
use crate::s3_client as s3c;
use crate::s3_client as s3client;
use crate::sio;
use crate::domain::kernel::pathx;
use crate::domain::kernel::units;
use crate::domain::kernel::objnames::hasBadPathComponent;
use crate::domain::kernel::objnames::sysReservedBucket;
use crate::domain::kernel::objnames::sysReservedBucketPath;
use crate::internal::amztime;
use crate::internal::auth;
use crate::internal::color;
use crate::internal::config;
use crate::internal::crypto;
use crate::internal::dsync;
use crate::internal::etag;
use crate::internal::event;
use crate::internal::grid;
use crate::internal::handlers;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::internal::ioutil;
use crate::internal::jwt as xjwt;
use crate::internal::kms;
use crate::internal::logger;
use crate::internal::mcontext;
use crate::internal::pubsub;
use crate::internal::rest;
use crate::internal::s3select;
use crate::internal::bucket::bandwidth;
use crate::internal::bucket::cors as bktcors;
use crate::internal::bucket::encryption as sse;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::bucket::versioning;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::config::api;
use crate::internal::config::dns;
use crate::internal::config::notify;
use crate::internal::config::storageclass;
use crate::internal::config::identity::ldap as idldap;
use crate::internal::config::identity::openid;
use crate::internal::hash::sha256;
use crate::kms_go::kes;
use crate::madmin::estream;
use crate::madmin::logger::log;
use crate::pkg::certs;
use crate::pkg::console;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::pkg::wildcard;
use crate::pkg::sync::errgroup;
use crate::s3_client::pkg::credentials;
use crate::s3_client::pkg::encrypt;
use crate::s3_client::pkg::set;
use crate::s3_client::pkg::tags;
use crate::vendor::gzhttp;
use s3lite_rt::io;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::net_http as nethttp;
use crate::vendor::net_http;
use crate::vendor::net_textproto as textproto;
use s3lite_urlkit as url;
use s3lite_xmlio as xml;
use crate::vendor::net_http::Handler;
use crate::vendor::net_http::HandlerFunc;
use crate::vendor::net_http::HeaderMap;
use crate::vendor::net_http::Request;
use crate::vendor::net_http::StatusBadRequest;
use futures::FutureExt;
use futures::future::BoxFuture;
use std::sync::LazyLock;
use parking_lot::Mutex as PLMutex;
use parking_lot::Mutex;
use parking_lot::RwLock as PLRwLock;
use parking_lot::RwLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use s3lite_rpc_proto::cmd::peer_s3_common::*;
use s3lite_types::reloc::iam::expClaim;
use s3lite_types::reloc::iam::ldapActualUser;
use s3lite_types::reloc::iam::ldapAttribPrefix;
use s3lite_types::reloc::iam::ldapUser;
use s3lite_types::reloc::iam::ldapUserN;
use s3lite_types::reloc::misc::compressionAlgorithmV1;
use s3lite_types::reloc::misc::compressionAlgorithmV2;
use s3lite_types::reloc::reserved::ReservedMetadataPrefix;
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use sha2::Digest;
use sha2::Sha256;
use std::collections::HashMap;
use std::io::BufRead;
use std::io::IsTerminal;
use std::io::Read;
use std::io::Write as _;
use std::io::Write;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::task::Poll;
use std::time::Duration;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::io::BufReader;
use tokio::io::ReadBuf;
use tokio::sync::mpsc;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use xxhash_rust::xxh3::xxh3_64;
pub fn newObjectLayerFn() -> Option<Arc<dyn ObjectLayer>> {
    app().infra.objects.clone()
}

pub fn setObjectLayer(o: Option<Arc<dyn ObjectLayer>>) {
    *app().infra.objects.write() = o;
}

/// contextCanceled returns whether a context is canceled.
pub fn contextCanceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

/// bgContext returns a context that can be used for async operations.
/// Cancellation/timeouts are removed, so parent cancellations/timeout will
/// not propagate from parent.
/// Context values are preserved.
/// This can be used for goroutines that live beyond the parent context.
pub fn bgContext(parent: &Ctx) -> Ctx {
    parent.without_cancel()
}

// serverDebugLog will enable debug printing
pub static serverDebugLog: LazyLock<bool> = LazyLock::new(|| env::Get("_S3LITE_SERVER_DEBUG", config::EnableOff) == config::EnableOn);

/// What a bootstrap trace event needs: the node name and the places the event goes to. Built from the process state
/// (`app`) or from the handles of an object layer (`&ObjectLayerDeps`).
#[derive(Clone, Copy)]
pub struct BootTrace<'a> {
    pub tele: &'a TeleState,
    pub rt: &'a RuntimeState,
}

impl<'a> From<&'a AppState> for BootTrace<'a> {
    fn from(app: &'a AppState) -> Self {
        Self { tele: &app.tele, rt: &app.rt }
    }
}

impl<'a> From<&'a ObjectLayerDeps> for BootTrace<'a> {
    fn from(deps: &'a ObjectLayerDeps) -> Self {
        Self { tele: deps.tele, rt: deps.rt }
    }
}

/// `bootstrapTraceMsg` over the process state, for the IAM stores that hold no state handle yet (the legacy accessor
/// of step C).
pub fn bootstrapTraceMsgLegacy(msg: &str) {
    bootstrapTraceMsg(app(), msg)
}

pub fn bootstrapTraceMsg<'a>(bt: impl Into<BootTrace<'a>>, msg: &str) {
    let app = bt.into();
    let info = madmin::TraceInfo {
        TraceType: madmin::TraceBootstrap,
        Time: UTCNow(),
        NodeName: app.rt.local_node_name.read().clone(),
        FuncName: "BOOTSTRAP".to_string(),
        Message: format!("{} {}", logger::getSource(2), msg),
        ..Default::default()
    };
    app.tele.bootstrap_tracer.Record(info.clone());

    if *serverDebugLog {
        println!("{}  bootstrap:  {}", chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), msg);
    }

    let noSubs = app.tele.trace.NumSubscribers(madmin::TraceBootstrap) == 0;
    if noSubs {
        return;
    }

    app.tele.trace.Publish(info);
}

pub async fn bootstrapTrace<'a, T>(bt: impl Into<BootTrace<'a>>, msg: &str, worker: impl std::future::Future<Output = T>) -> T {
    let app = bt.into();
    if *serverDebugLog {
        println!("{}  bootstrap:  {}", chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), msg);
    }

    let now = std::time::Instant::now();
    let ret = worker.await;
    let dur = now.elapsed();

    let info = madmin::TraceInfo {
        TraceType: madmin::TraceBootstrap,
        Time: UTCNow(),
        NodeName: app.rt.local_node_name.read().clone(),
        FuncName: "BOOTSTRAP".to_string(),
        Message: format!("{} {} (duration: {:?})", logger::getSource(2), msg, dur),
        ..Default::default()
    };
    app.tele.bootstrap_tracer.Record(info.clone());

    if app.tele.trace.NumSubscribers(madmin::TraceBootstrap) == 0 {
        return ret;
    }

    app.tele.trace.Publish(info);
    ret
}

pub fn configRetriableErrors(err: Option<&Error>) -> bool {
    let Some(err) = err else { return false };

    let notInitialized = err.to_string().contains("Server not initialized, please try again") ||
        s3lite_errkit::has(err, &PeerError::ServerNotInitialized);

    // Initializing sub-systems needs a retry mechanism for
    // the following reasons:
    //  - Read quorum is lost just after the initialization
    //    of the object layer.
    //  - Write quorum not met when upgrading configuration
    //    version is needed, migration is needed etc.

    // One of these retriable errors shall be retried.
    logger::errors_Is_msg(err, &StorageError::DiskNotFound.to_string()) ||
        logger::errors_Is_msg(err, &ConfigError::NotFound.to_string()) ||
        logger::errors_Is_msg(err, "context deadline exceeded") ||
        logger::errors_Is_msg(err, &ErasureError::WriteQuorum.to_string()) ||
        logger::errors_Is_msg(err, &ErasureError::ReadQuorum.to_string()) ||
        logger::errors_Is_msg(err, "unexpected EOF") ||
        s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some() ||
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some() ||
        isErrObjectNotFound(err) ||
        isErrBucketNotFound(err) ||
        logger::errors_Is_msg(err, "i/o timeout") || // os.ErrDeadlineExceeded
        notInitialized
}

pub const bucketTargetsFile: &str = "bucket-targets.json";

pub const bucketQuotaConfigFile: &str = "quota.json";

pub const objectLockConfig: &str = "object-lock.xml";

pub const bucketTaggingConfig: &str = "tagging.xml";

pub const bucketReplicationConfig: &str = "replication.xml";

pub const bucketVersioningConfig: &str = "versioning.xml";

// Policy configuration file.
pub const bucketPolicyConfig: &str = "policy.json";

// Bucket Encryption configuration file name.
pub const bucketSSEConfig: &str = "bucket-encryption.xml";

// Lifecycle configuration file.
pub const bucketLifecycleConfig: &str = "lifecycle.xml";

pub const bucketNotificationConfig: &str = "notification.xml";

// PoolOpError - why a decommission or rebalance request is refused or stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PoolOpError {
    #[error("Decommission cannot be started, rebalance is already in progress")]
    DecommissionRebalanceAlreadyRunning,
    #[error("Rebalance cannot be started, decommission is already in progress")]
    RebalanceDecommissionAlreadyRunning,
    #[error("decommission is already in progress")]
    DecommissionAlreadyRunning,
    #[error("decommission is complete, please remove the servers from command-line")]
    DecommissionComplete,
    #[error("decommission is not in progress")]
    DecommissionNotStarted,
    #[error("rebalance not started")]
    RebalanceNotStarted,
}

// getTokenSigningKey returns secret key used to sign JWT session tokens
pub fn getTokenSigningKey() -> Result<String> {
    let repl = &app().repl;
    let secret = app().iam.active_cred.read().SecretKey.clone();
    if repl.site_replication_sys.isEnabled() {
        // globalSiteReplicatorCred.Get is async while getTokenSigningKey has ~12 sync callers (IAM store, JWT
        // claim extraction, a batch_authz trait impl): bridged with the shared helper.
        let secretKey = s3lite_rt::block_on(repl.site_replicator_cred.Get(&app().iam))?;
        return Ok(secretKey);
    }
    Ok(secret)
}

pub const subClaim: &str = "sub";

// JWT claim to check the parent user
pub const parentClaim: &str = "parent";

// Role Claim key
pub const roleArnClaim: &str = "roleArn";

// STS revoke type claim key
pub const tokenRevokeTypeClaim: &str = "tokenRevokeType";

pub const stsRequestBodyLimit: i64 = 10 * (1 << 20); // 10 MiB

pub fn cloneDrives(drives: &PLRwLock<HashMap<String, Arc<dyn StorageAPI>>>) -> Vec<Option<Arc<dyn StorageAPI>>> {
    let drives = drives.read();
    let mut copyDrives: Vec<Option<Arc<dyn StorageAPI>>> = Vec::with_capacity(drives.len());
    for drive in drives.values() {
        copyDrives.push(Some(drive.clone()));
    }
    copyDrives
}

pub fn getRemoteInstanceTransport() -> Option<Arc<dyn http::RoundTripper>> {
    let rt = app().repl.remote_instance_transport.read().unwrap().clone();
    if let Some(rt) = rt {
        return Some(rt);
    }
    None
}

pub fn setRemoteInstanceTransport(tr: Arc<dyn http::RoundTripper>) {
    *app().repl.remote_instance_transport.write().unwrap() = Some(tr);
}

// copyRewritesObjectData reports whether the object layer stores new object data
// for this copy instead of updating metadata in place or adding a
// self-referential version. The selected pool must contain the source data to
// add a reference. metadataOnly already excludes legacy sources, which the
// object layer always rewrites.
pub fn copyRewritesObjectData(metadataOnly: bool, srcOpts: &ObjectOptions, dstOpts: &ObjectOptions) -> bool {
    if !metadataOnly || dstOpts.copyPlan.as_ref().is_some_and(|v| v.rewrite) {
        return true;
    }
    if !dstOpts.VersionID.is_empty() && srcOpts.VersionID == dstOpts.VersionID {
        // In-place update of the addressed version.
        return false;
    } else if !dstOpts.Versioned && srcOpts.VersionID.is_empty() {
        // In-place update of an unversioned object.
        return false;
    } else if dstOpts.Versioned && srcOpts.VersionID != dstOpts.VersionID {
        // A new version referencing the existing data.
        return false;
    }
    true
}

pub fn isRemoteTaggingNotFound(err: Option<&Error>) -> bool {
    if err.is_none() {
        return false;
    }
    let code = s3client::ToErrorResponse(err.unwrap()).Code;
    code == "NoSuchKey" || code == "NoSuchVersion"
}


// When an upload exceeds encryptBufferThreshold ...
pub const encryptBufferThreshold: i64 = 1 << 20;

// add an input buffer of this size.
pub const encryptBufferSize: i64 = 1 << 20;

// Go mutates the shared *TraceCtxt in place (tc.FuncName = ..; tc.ResponseRecorder.LogErrBody = true); TraceCtxt
// and the response recorder stats are internally synchronized for that.
pub fn setTraceFuncName(tc: &Arc<mcontext::TraceCtxt>, funcName: &str, logErrBody: bool) {
    tc.SetFuncName(funcName);
    if logErrBody {
        tc.SetLogErrBody();
    }
}

// TraceCtxt stored in the request context by the HTTP tracer (Go: `r.Context().Value(mcontext.ContextTraceKey).(*mcontext.TraceCtxt)`).
pub fn traceCtxtOf(r: &http::Request) -> Option<Arc<mcontext::TraceCtxt>> {
    r.Context().value::<Arc<mcontext::TraceCtxt>>()
}

// parseAmzDateHeader - parses supported amz date headers, in
// supported amz date formats.
pub fn parseAmzDateHeader(req: &http::Request) -> (Timestamp, APIErrorCode) {
    for amzDateHeader in amzDateHeaders.iter() {
        let amzDateStr = req.Header.Get(amzDateHeader);
        if !amzDateStr.is_empty() {
            let Ok(t) = amztime::Parse(&amzDateStr) else { return (Timestamp::default(), ErrMalformedDate) };
            return (t, ErrNone);
        }
    }
    // Date header missing.
    (Timestamp::default(), ErrMissingDateHeader)
}

// error returned when remote tier is not found
pub static errTierNotFound: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierNotFound".to_string(),
    Message: "Specified remote tier was not found".to_string(),
    StatusCode: 404, // http.StatusNotFound
});

// error returned when remote tier name is not in uppercase
pub static errTierNameNotUppercase: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierNameNotUpperCase".to_string(),
    Message: "Tier name must be in uppercase".to_string(),
    StatusCode: 400, // http.StatusBadRequest
});

// error returned when remote tier already exists
pub static errTierAlreadyExists: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierAlreadyExists".to_string(),
    Message: "Specified remote tier already exists".to_string(),
    StatusCode: 409, // http.StatusConflict
});


pub fn checkDiskFatalErrs(errs: &[Option<anyhow::Error>]) -> Option<anyhow::Error> {
    // This returns a common error if all errors are
    // same errors, then there is no point starting
    // the server.
    macro_rules! chk {
        ($e:expr_2021) => {
            if countErrs(errs, Some(&$e as &dyn s3lite_errkit::ErrMatch)) == errs.len() {
                return Some($e.into());
            }
        };
    }
    chk!(StorageError::UnsupportedDisk);
    chk!(StorageError::DiskAccessDenied);
    chk!(StorageError::FileAccessDenied);
    chk!(StorageError::DiskNotDir);
    chk!(StorageError::FaultyDisk);
    chk!(StorageError::XLBackend);

    None
}

// getStorageViaEndpoint returns the drive UNGUARDED. It is for local callers
// only, whose arguments the server itself constructed. Anything serving a
// remote peer must go through storageRESTServer.getStorage(), which wraps this
// in guardedStorage to reject traversal in wire-supplied paths.
pub fn getStorageViaEndpoint(drives: &LocalDrives, endpoint: &Endpoint) -> Option<Arc<dyn StorageAPI>> {
    drives.via_endpoint(endpoint)
}

// canonicalizeETag returns ETag with leading and trailing double-quotes removed,
// if any present
pub fn canonicalizeETag(etag: &str) -> String {
    etagRegex.replace_all(etag, "$1").to_string()
}

pub async fn deleteObjectVersions(
    app: &AppState,
    o: &dyn ObjectLayer,
    bucket: &str,
    toDel: Vec<ObjectToDelete>,
    lcEvent: &[lifecycle::Event],
) {
    let mut toDel = toDel;
    let mut remaining = toDel.clone();
    while !remaining.is_empty() {
        if toDel.len() > maxDeleteList as usize {
            remaining = toDel[maxDeleteList as usize..].to_vec();
            toDel.truncate(maxDeleteList as usize);
        } else {
            remaining = Vec::new();
        }
        let vc = app.buckets.bucket_versioning_sys.Get(bucket).await.unwrap_or_default();
        let (deletedObjs, errs) = o
            .DeleteObjects(
                &GlobalContext, bucket,
                toDel.clone(),
                ObjectOptions {
                    PrefixEnabledFn: Some({
                        let vc = vc.clone();
                        Arc::new(move |prefix: &str| vc.PrefixEnabled(prefix))
                    }),
                    VersionSuspended: vc.Suspended(),
                    Expiration: ExpirationOptions { Expire: true, ..Default::default() },
                    ..Default::default()
                },
            )
            .await;

        for (i, dobj) in deletedObjs.iter().enumerate() {
            if let Some(err) = errs[i].as_ref()
                && !isErrObjectNotFound(err) && !isErrVersionNotFound(err) {
                    // Only a completed delete, or one confirmed already absent, is
                    // a removal. After a refusal, a quorum, configuration or any
                    // other error the version may remain; never announce it as
                    // removed. Report it as not done; the next scan re-evaluates
                    // it.
                    let oi = ObjectInfo {
                        Bucket: bucket.to_string(),
                        Name: toDel[i].ObjectName.clone(),
                        VersionID: toDel[i].VersionID.clone(),
                        ..Default::default()
                    };
                    let traceFn = app.ilm.lifecycle_sys.trace(oi.clone());
                    reportILMExpiryNotDone(
                        &app.ilm, &GlobalContext, &oi,
                        lcEvent[i].clone(),
                        lcEventSrc_Scanner,
                        Some(err),
                        &format!("noncurrent-expiry{}", oi.Name),
                        &|event: &str, metadata: HashMap<String, String>, e: Option<&Error>| traceFn(event, Some(metadata), e),
                    );
                    continue;
                }
            let oi = ObjectInfo {
                Bucket: bucket.to_string(),
                Name: dobj.ObjectName.clone(),
                VersionID: dobj.VersionID.clone(),
                ..Default::default()
            };
            let traceFn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync> = Arc::from(app.ilm.lifecycle_sys.trace(oi.clone()));
            let tags = newLifecycleAuditEvent(lcEventSrc_Scanner, lcEvent[i].clone()).Tags();

            // Send audit for the lifecycle delete operation
            auditLogLifecycle(&GlobalContext, oi, ILMExpiry, tags, traceFn);

            let mut evArgs = eventArgs {
                EventName: event::ObjectRemovedDelete,
                BucketName: bucket.to_string(),
                Object: ObjectInfo {
                    Name: dobj.ObjectName.clone(),
                    VersionID: dobj.VersionID.clone(),
                    ..Default::default()
                },
                UserAgent: "Internal: [ILM-Expiry]".to_string(),
                Host: app.rt.local_node_name.read().clone(),
                ..Default::default()
            };
            if let Some(err) = errs[i].as_ref() {
                evArgs.RespElements = HashMap::from([(
                    "error".to_string(),
                    format!("failed to delete {}({}), with error {}", dobj.ObjectName, dobj.VersionID, err),
                )]);
            }
            sendEventTo(app, evArgs);
        }
        toDel = remaining.clone();
    }
}
pub const healthCheckPathPrefix: &str = "/minio/health"; // sysReservedBucketPath + healthCheckPath

pub const healthCheckReadinessPath: &str = "/ready";

pub const healthCheckLivenessPath: &str = "/live";







// Keep the inherited user agent field order stable while identifying s3.lite as
// the maintained product. The style is:
//
//	s3.lite (<OS>; <ARCH>[; <MODE>][; dcos][; kubernetes][; docker][; source]) <VERSION> <RELEASE-TAG> <COMMIT-ID> [universe-<PACKAGE-NAME>] [helm-<HELM-VERSION>]
pub fn getUserAgent(mode: impl AsRef<str>) -> String {
    let mode: &str = mode.as_ref();
    let mut userAgentParts: Vec<String> = vec![];
    // Helper function to concisely append a pair of strings to a
    // the user-agent slice.
    let mut uaAppend = |p: &str, q: &str| {
        userAgentParts.push(p.to_string());
        userAgentParts.push(q.to_string());
    };
    uaAppend(SrvUAName, " (");
    uaAppend("", std::env::consts::OS);
    uaAppend("; ", std::env::consts::ARCH);
    if !mode.is_empty() {
        uaAppend("; ", mode);
    }
    if IsDCOS() {
        uaAppend("; ", "dcos");
    }
    if IsKubernetes() {
        uaAppend("; ", "kubernetes");
    }
    if IsDocker() {
        uaAppend("; ", "docker");
    }
    if IsBOSH() {
        uaAppend("; ", "bosh");
    }
    if IsSourceBuild() {
        uaAppend("; ", "source");
    }

    uaAppend(" ", Version);
    uaAppend(" ", ReleaseTag);
    uaAppend(" ", CommitID);
    if IsDCOS() {
        let universePkgVersion = env::Get("MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION", "");
        // On DC/OS environment try to the get universe package version.
        if !universePkgVersion.is_empty() {
            uaAppend(" universe-", &universePkgVersion);
        }
    }

    if IsKubernetes() {
        // In Kubernetes environment, try to fetch the helm package version
        let helmChartVersion = getHelmVersion("/podinfo/labels");
        if !helmChartVersion.is_empty() {
            uaAppend(" helm-", &helmChartVersion);
        }
        // In Kubernetes environment, try to fetch the Operator, VSPHERE plugin version
        let opVersion = env::Get("S3LITE_OPERATOR_VERSION", "");
        if !opVersion.is_empty() {
            uaAppend(" operator-", &opVersion);
        }
        let vsphereVersion = env::Get("S3LITE_VSPHERE_PLUGIN_VERSION", "");
        if !vsphereVersion.is_empty() {
            uaAppend(" vsphere-plugin-", &vsphereVersion);
        }
    }

    if IsPCFTile() {
        let pcfTileVersion = env::Get("S3LITE_PCF_TILE_VERSION", "");
        if !pcfTileVersion.is_empty() {
            uaAppend(" pcf-tile-", &pcfTileVersion);
        }
    }
    uaAppend("; ", "");

    if let Some(cpu) = host_stats::cpu_model() {
        uaAppend(
            " CPU ",
            &format!(
                "(total_cpus:{}, total_cores:{}; vendor:{}; family:{}; model:{}; stepping:{}; model_name:{})",
                cpu.total_cpus, cpu.total_cores, cpu.vendor, cpu.family, cpu.model, cpu.stepping, cpu.model_name
            ),
        );
    }
    uaAppend(")", "");

    userAgentParts.join("")
}

// serverConnStats holds transferred bytes from/to the server
#[derive(Debug, Clone, Default)]
pub struct serverConnStats {
    pub internodeInputBytes: u64,
    pub internodeOutputBytes: u64,
    pub s3InputBytes: u64,
    pub s3OutputBytes: u64,
}

// ServerHTTPAPIStats holds total number of HTTP operations from/to the server,
// including the average duration the call was spent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPAPIStats {
    #[serde(rename = "apiStats")]
    pub APIStats: HashMap<String, i64>,
}

// ServerHTTPStats holds all type of http operations performed to/from the server
// including their average execution time.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPStats {
    #[serde(rename = "s3RequestsInQueue")]
    pub S3RequestsInQueue: i32,
    #[serde(rename = "s3RequestsIncoming")]
    pub S3RequestsIncoming: u64,
    #[serde(rename = "currentS3Requests")]
    pub CurrentS3Requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Requests")]
    pub TotalS3Requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Errors")]
    pub TotalS3Errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS35xxErrors")]
    pub TotalS35xxErrors: ServerHTTPAPIStats,
    #[serde(rename = "totalS34xxErrors")]
    pub TotalS34xxErrors: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Canceled")]
    pub TotalS3Canceled: ServerHTTPAPIStats,
    #[serde(rename = "totalS3RejectedAuth")]
    pub TotalS3RejectedAuth: u64,
    #[serde(rename = "totalS3RejectedTime")]
    pub TotalS3RejectedTime: u64,
    #[serde(rename = "totalS3RejectedHeader")]
    pub TotalS3RejectedHeader: u64,
    #[serde(rename = "totalS3RejectedInvalid")]
    pub TotalS3RejectedInvalid: u64,
}

// PeerLocks holds server information result of one node
#[derive(Debug, Clone, Default)]
pub struct PeerLocks {
    pub Addr: String,
    pub Locks: HashMap<String, Vec<lockRequesterInfo>>,
}

// ServerProperties holds some server information such as, version, region
// uptime, etc..
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerProperties {
    #[serde(rename = "uptime")]
    pub Uptime: i64,
    #[serde(rename = "version")]
    pub Version: String,
    #[serde(rename = "commitID")]
    pub CommitID: String,
    #[serde(rename = "deploymentID")]
    pub DeploymentID: String,
    #[serde(rename = "region")]
    pub Region: String,
    #[serde(rename = "sqsARN")]
    pub SQSARN: Vec<String>,
}

pub fn embedFileInZip(zipWriter: &mut ZipOut, name: &str, data: &[u8], fileMode: FileMode) -> Result<()> {
    // Send profiling data to zip as file
    zipWriter.add(name, fileMode.0, UTCNow(), &mut std::io::Cursor::new(data))
}

/// ZipOut streams the admin exports (inspect, bucket and IAM metadata, profiles) as a zip. Entries carry data
/// descriptors, so the sink never has to seek; `close` writes the central directory and may be called twice.
pub struct ZipOut {
    zw: Option<zip::ZipWriter<zip::write::StreamWriter<Box<dyn std::io::Write + Send>>>>,
}

fn zipEntryOptions(mode: u32, mtime: Timestamp) -> zip::write::SimpleFileOptions {
    let part = |v: u32| u8::try_from(v).unwrap_or(0);
    let year = u16::try_from(chrono::Datelike::year(&*mtime)).unwrap_or(1980);
    let stamp = zip::DateTime::from_date_and_time(
        year,
        part(chrono::Datelike::month(&*mtime)),
        part(chrono::Datelike::day(&*mtime)),
        part(chrono::Timelike::hour(&*mtime)),
        part(chrono::Timelike::minute(&*mtime)),
        part(chrono::Timelike::second(&*mtime)),
    );
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(mode & 0o777)
        .last_modified_time(stamp.unwrap_or(zip::DateTime::DEFAULT))
        .large_file(true)
}

impl ZipOut {
    pub fn new(w: Box<dyn std::io::Write + Send>) -> ZipOut {
        ZipOut { zw: Some(zip::ZipWriter::new_stream(w)) }
    }

    /// add writes one entry (a name that ends in a slash is a directory).
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, r: &mut dyn std::io::Read) -> Result<()> {
        let opts = zipEntryOptions(mode, mtime);
        let zw = self.zw.as_mut().ok_or_else(|| anyhow!("zip: writer closed"))?;
        if name.ends_with('/') {
            zw.add_directory(name, opts)?;
            return Ok(());
        }
        zw.start_file(name, opts)?;
        std::io::copy(r, zw)?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(zw) = self.zw.take() {
            zw.finish()?;
        }
        Ok(())
    }
}

/// ZipIn is an uploaded zip held in memory (bucket metadata and IAM imports).
pub struct ZipIn {
    zr: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
}

impl ZipIn {
    pub fn new(data: Vec<u8>) -> Result<ZipIn> {
        Ok(ZipIn { zr: zip::ZipArchive::new(std::io::Cursor::new(data))? })
    }

    pub fn names(&self) -> Vec<String> {
        self.zr.file_names().flatten().map(std::borrow::Cow::into_owned).collect()
    }

    /// open returns the named entry; a missing one is an `io::ErrorKind::NotFound` error.
    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>> {
        self.zr.by_name(name).map_err(|e| match e {
            zip::result::ZipError::FileNotFound => std::io::Error::new(std::io::ErrorKind::NotFound, format!("open {name}: file does not exist")).into(),
            e => anyhow::Error::from(e),
        })
    }

    pub fn size(&mut self, name: &str) -> i64 {
        self.open(name).map_or(0, |f| f.size() as i64)
    }
}

pub static adminPathPrefix: LazyLock<String> = LazyLock::new(|| format!("{}{}", sysReservedBucketPath, "/admin"));

pub static adminAPIVersionPrefix: LazyLock<String> = LazyLock::new(|| format!("{SlashSeparator}{adminAPIVersion}"));

pub const adminAPISiteReplicationNetPerf: &str = "/site-replication/netperf";

pub const adminAPISiteReplicationDevNull: &str = "/site-replication/devnull";

pub async fn listBucketsLocal(drives: &LocalDrives, ctx: &Ctx, opts: BucketOptions, sys: &SysDirs) -> Result<Vec<BucketInfo>> {
    let localDrives = drives.snapshot();

    let quorum = localDrives.len() / 2;

    let mut buckets: Vec<BucketInfo> = Vec::with_capacity(32);
    let healBuckets = dashmap::DashMap::<String, VolInfo>::new();

    // lists all unique buckets across drives.
    listAllBuckets(ctx, &localDrives, &healBuckets, quorum as i64, sys).await?;

    // include deleted buckets in listBuckets output
    let deletedBuckets = dashmap::DashMap::<String, VolInfo>::new();

    if opts.Deleted {
        // lists all deleted buckets across drives.
        listDeletedBuckets(ctx, &localDrives, &deletedBuckets, quorum, sys).await?;
    }

    for entry in healBuckets.iter() {
        let volInfo = entry.value();
        let mut bi = BucketInfo { Name: volInfo.Name.clone(), Created: volInfo.Created, ..Default::default() };
        if let Some(vi) = deletedBuckets.get(&volInfo.Name) {
            bi.Deleted = vi.Created;
        }
        buckets.push(bi);
    }

    for entry in deletedBuckets.iter() {
        let v = entry.value();
        if !healBuckets.contains_key(&v.Name) {
            buckets.push(BucketInfo { Name: v.Name.clone(), Deleted: v.Created, ..Default::default() });
        }
    }

    Ok(buckets)
}

pub async fn healBucketLocal(drives: &LocalDrives, ctx: &Ctx, bucket: &str, opts: madmin::HealOpts, sys: &SysDirs) -> Result<madmin::HealResultItem> {
    let localDrives = drives.snapshot();

    // Initialize sync waitgroup.
    let g = errgroup::WithNErrs(localDrives.len());

    // Disk states slices
    let beforeState: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); localDrives.len()]));
    let afterState: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); localDrives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let beforeState = beforeState.clone();
        let afterState = afterState.clone();
        g.Go(async move {
            let Some(localDrive) = localDrive else {
                beforeState.lock()[index] = madmin::DriveStateOffline.to_string();
                afterState.lock()[index] = madmin::DriveStateOffline.to_string();
                return Err(StorageError::DiskNotFound.into());
            };

            beforeState.lock()[index] = madmin::DriveStateOk.to_string();
            afterState.lock()[index] = madmin::DriveStateOk.to_string();

            if bucket == sysReservedBucket {
                return Ok(());
            }

            let serr = localDrive.StatVol(&ctx, bucket.clone()).await;
            if let Err(serr) = serr {
                if s3lite_errkit::has(&serr, &StorageError::DiskNotFound) {
                    beforeState.lock()[index] = madmin::DriveStateOffline.to_string();
                    afterState.lock()[index] = madmin::DriveStateOffline.to_string();
                    return Err(serr);
                }
                if !s3lite_errkit::has(&serr, &StorageError::VolumeNotFound) {
                    beforeState.lock()[index] = madmin::DriveStateCorrupt.to_string();
                    afterState.lock()[index] = madmin::DriveStateCorrupt.to_string();
                    return Err(serr);
                }

                beforeState.lock()[index] = madmin::DriveStateMissing.to_string();
                afterState.lock()[index] = madmin::DriveStateMissing.to_string();

                return Err(serr);
            }
            Ok(())
        }, index);
    }

    let mut errs = g.Wait().await;

    // Initialize heal result info
    let mut res = madmin::HealResultItem {
        Type: madmin::HealItemBucket,
        Bucket: bucket.to_string(),
        DiskCount: localDrives.len(),
        SetCount: -1, // explicitly set an invalid value -1, for bucket heal scenario
        ..Default::default()
    };

    // mutate only if not a dry-run
    if opts.DryRun {
        return Ok(res);
    }

    let beforeStateV = beforeState.lock().clone();
    for i in 0..beforeStateV.len() {
        res.Before.Drives.push(madmin::HealDriveInfo {
            UUID: String::new(),
            Endpoint: localDrives[i].as_ref().unwrap().Endpoint().String(),
            State: beforeStateV[i].clone(),
        });
    }

    // check dangling and delete bucket only if its not a meta bucket
    if !sys.is_meta_bucket(bucket) && !isAllBucketsNotFound(&errs) && opts.Remove {
        let g = errgroup::WithNErrs(localDrives.len());
        for index in 0..localDrives.len() {
            let localDrive = localDrives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            g.Go(async move {
                let localDrive = localDrive.ok_or_else(|| anyhow::Error::from(StorageError::DiskNotFound))?;
                let _ = localDrive.DeleteVol(&ctx, bucket.clone(), false).await;
                Ok(())
            }, index);
        }

        g.Wait().await;
    }

    // Create the lost volume only if its not marked for delete
    if !opts.Remove {
        // Initialize sync waitgroup.
        let g = errgroup::WithNErrs(localDrives.len());

        // Make a volume entry on all underlying storage disks.
        for index in 0..localDrives.len() {
            let localDrive = localDrives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let beforeState = beforeState.clone();
            let afterState = afterState.clone();
            let errIndex = s3lite_errkit::share_slot(&mut errs[index]);
            g.Go(async move {
                if beforeState.lock()[index] == madmin::DriveStateMissing {
                    let err = localDrive.unwrap().MakeVol(&ctx, bucket.clone()).await;
                    if err.is_ok() {
                        afterState.lock()[index] = madmin::DriveStateOk.to_string();
                    }
                    return err;
                }
                errIndex.map_or(Ok(()), Err)
            }, index);
        }

        errs = g.Wait().await;
    }

    let afterStateV = afterState.lock().clone();
    for i in 0..afterStateV.len() {
        res.After.Drives.push(madmin::HealDriveInfo {
            UUID: String::new(),
            Endpoint: localDrives[i].as_ref().unwrap().Endpoint().String(),
            State: afterStateV[i].clone(),
        });
    }
    Ok(res)
}

pub async fn getBucketInfoLocal(drives: &LocalDrives, ctx: &Ctx, bucket: &str, opts: BucketOptions, sys: &SysDirs) -> Result<BucketInfo> {
    let localDrives = drives.snapshot();

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);
    let bucketsInfo: Arc<parking_lot::Mutex<Vec<BucketInfo>>> = Arc::new(parking_lot::Mutex::new(vec![BucketInfo::default(); localDrives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        let sys = sys.clone();
        let bucketsInfo = bucketsInfo.clone();
        g.Go(async move {
            let Some(localDrive) = localDrive else { return Err(StorageError::DiskNotFound.into()) };
            let volInfo = match localDrive.StatVol(&ctx, bucket.clone()).await {
                Err(err) => {
                    if opts.Deleted {
                        let dvi = localDrive.StatVol(&ctx, (pathJoin(&[sys.meta(), bucketMetaPrefix, deletedBucketsPrefix, &bucket])).clone()).await;
                        match dvi {
                            Err(derr) => return Err(err),
                            Ok(dvi) => {
                                bucketsInfo.lock()[index] = BucketInfo { Name: bucket.clone(), Deleted: dvi.Created, ..Default::default() };
                                return Ok(());
                            }
                        }
                    }
                    return Err(err);
                }
                Ok(v) => v,
            };

            bucketsInfo.lock()[index] = BucketInfo { Name: bucket.clone(), Created: volInfo.Created, ..Default::default() };
            Ok(())
        }, index);
    }

    let mut errs = g.Wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    if let Some(err) = reduceReadQuorumErrs(ctx, &mut errs, &ignored, (localDrives.len() / 2) as i64) {
        return Err(err);
    }

    let bucketsInfo = bucketsInfo.lock().clone();
    let mut bucketInfo = BucketInfo::default();
    for (i, err) in errs.iter().enumerate() {
        if err.is_none() {
            bucketInfo = bucketsInfo[i].clone();
            break;
        }
    }

    Ok(bucketInfo)
}

pub async fn makeBucketLocal(drives: &LocalDrives, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
    let localDrives = drives.snapshot();

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        g.Go(async move {
            let Some(localDrive) = localDrive else { return Err(StorageError::DiskNotFound.into()) };
            let err = localDrive.MakeVol(&ctx, bucket.clone()).await;
            if let Err(e) = &err
                && opts.ForceCreate && s3lite_errkit::has(e, &StorageError::VolumeExists) {
                    // No need to return error when force create was
                    // requested.
                    return Ok(());
                }
            err
        }, index);
    }

    let mut errs = g.Wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    reduceWriteQuorumErrs(ctx, &mut errs, &ignored, ((localDrives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

pub async fn deleteBucketLocal(drives: &LocalDrives, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
    let localDrives = drives.snapshot();

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        g.Go(async move {
            let Some(localDrive) = localDrive else { return Err(StorageError::DiskNotFound.into()) };
            localDrive.DeleteVol(&ctx, bucket.clone(), opts.Force).await
        }, index);
    }

    let mut waited = g.Wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    reduceWriteQuorumErrs(ctx, &mut waited, &ignored, ((localDrives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

pub fn newHTTPServerFn() -> Option<Arc<xhttp::Server>> {
    newHTTPServerOf(app())
}

/// The HTTP server of `app` (the slot is guarded like the object layer slot).
pub fn newHTTPServerOf(app: &AppState) -> Option<Arc<xhttp::Server>> {
    let _g = app.infra.obj_layer_mutex.read();
    app.life.http_server.read().clone()
}

pub fn setHTTPServer(app: &AppState, h: Option<Arc<xhttp::Server>>) {
    let _g = app.infra.obj_layer_mutex.write();
    *app.life.http_server.write() = h;
}

pub fn parseJSONBody<T: serde::de::DeserializeOwned>(ctx: &Ctx, body: &mut dyn Read, v: &mut T, encryptionKey: &str) -> Result<()> {
    let mut data = Vec::new();
    if let Err(err) = body.read_to_end(&mut data) {
        return Err(anyhow::Error::new(SRError {
            Cause: Some(Arc::new(anyhow::Error::from(err))),
            Code: ErrSiteReplicationInvalidRequest,
        }));
    }
    if !encryptionKey.is_empty() {
        data = match madmin::DecryptData(encryptionKey, std::io::Cursor::new(data)) {
            Ok(d) => d,
            Err(err) => {
                return Err(anyhow::Error::new(SRError {
                    Cause: Some(Arc::new(err)),
                    Code: ErrSiteReplicationInvalidRequest,
                }));
            }
        };
    }
    *v = serde_json::from_slice(&data)?;
    Ok(())
}

// multipartChecksumType returns the base checksum type recorded when a
// multipart upload was created. The boolean reports whether an algorithm was
// recorded at all.
pub fn multipartChecksumType(metadata: &HashMap<String, String>) -> (hash::ChecksumType, bool) {
    let algorithm = metadata.get(hash::SrvMultipartChecksum).cloned().unwrap_or_default();
    if algorithm.is_empty() {
        return (hash::ChecksumNone, false);
    }
    let t = hash::NewChecksumType(&algorithm, &metadata.get(hash::SrvMultipartChecksumType).cloned().unwrap_or_default());
    if !t.IsSet() {
        return (t, true);
    }
    (t.Base(), true)
}

// prepareMultipartChecksumReader validates a supplied part checksum algorithm,
// or installs a server-side hasher when the client omitted the optional
// checksum. It must run before compression or encryption can consume reader.
pub fn prepareMultipartChecksumReader(reader: &hash::Reader, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<()> {
    let (want, ok) = multipartChecksumType(metadata);
    if !ok {
        return Ok(());
    }

    let mut got = reader.ContentCRCType();
    if !got.IsSet() && reader.ServerSideChecksumType().IsSet() {
        got = reader.ServerSideChecksumType();
    }
    if !want.IsSet() || (got.IsSet() && got.Base() != want) {
        return Err(anyhow::Error::new(InvalidArgument {
            Bucket: bucket.to_string(),
            Object: object.to_string(),
            Err: Some(anyhow!("checksum missing, want {:?}, got {:?}",
                metadata.get(hash::SrvMultipartChecksum).cloned().unwrap_or_default(), got.String()).into()),
            ..Default::default()
        }));
    }
    if !got.IsSet() {
        reader.AddServerSideChecksumHasher(want);
    }
    Ok(())
}

// getClusterMetaInfo gets information of the current cluster and
// returns it.
// This is not a critical function, and it is allowed
// to fail with a ten seconds timeout, returning nil.
pub async fn getClusterMetaInfo(ctx: &Ctx) -> Vec<u8> {
    let objectAPI = newObjectLayerFn();
    if objectAPI.is_none() {
        return Vec::new();
    }
    let objectAPI = objectAPI.unwrap();

    // Add a ten seconds timeout because getting profiling data
    // is critical for debugging, in contrary to getting cluster info
    let ctx = ctx.with_timeout(Duration::from_secs(10)); let cancel = ctx.clone();
    let _cancel = scopeguard::guard((), |_| { cancel.cancel(); });

    let (resultTx, mut resultCh) = mpsc::channel::<madmin::ClusterRegistrationInfo>(1); // TODO(port): unbuffered Go channel

    {
        let ctx = ctx.clone();
        tokio::spawn(async move {
            // defer xioutil.SafeClose(resultCh) -- closed when resultTx drops

            let mut ci = madmin::ClusterRegistrationInfo::default();
            let rt = &app().rt;
            ci.Info.NoOfServerPools = rt.endpoints.read().len() as i64;
            ci.Info.NoOfServers = totalNodeCount(rt);
            ci.Info.SrvVersion = Version.to_string();

            // `si` is scoped so it is not kept alive across the later await points.
            {
                let si = objectAPI.StorageInfo(&ctx, false).await;

                ci.Info.NoOfDrives = si.Disks.len() as i64;
                for disk in si.Disks.iter() {
                    ci.Info.TotalDriveSpace += disk.TotalSpace;
                    ci.Info.UsedDriveSpace += disk.UsedSpace;
                }
            }

            let dataUsageInfo = loadDataUsageFromBackend(&ctx.to_token(), objectAPI.clone()).await.unwrap_or_default();

            ci.UsedCapacity = dataUsageInfo.ObjectsTotalSize;
            ci.Info.NoOfBuckets = dataUsageInfo.BucketsCount;
            ci.Info.NoOfObjects = dataUsageInfo.ObjectsTotalCount;

            ci.DeploymentID = globalDeploymentID();
            ci.ClusterName = format!("{}-servers-{}-disks-{}", ci.Info.NoOfServers, ci.Info.NoOfDrives, ci.Info.SrvVersion);

            tokio::select! {
                _ = resultTx.send(ci) => {}
                _ = ctx.cancelled() => {
                    return;
                }
            }
        });
    }

    tokio::select! {
        _ = ctx.cancelled() => {
            Vec::new()
        }
        ci = resultCh.recv() => {
            let ci = ci.unwrap_or_default();
            // json.MarshalIndent(ci, "", "  ")
            match serde_json::to_vec_pretty(&ci) {
                Ok(out) => out,
                Err(err) => {
                    bugLogIf(&ctx, anyhow::Error::from(err), &[]);
                    Vec::new()
                }
            }
        }
    }
}

pub const xSrvErrCodeHeader: &str = "x-minio-error-code";

pub const xSrvErrDescHeader: &str = "x-minio-error-desc";

// Admin API errors
pub const AdminUpdateUnexpectedFailure: &str = "XMinioAdminUpdateUnexpectedFailure";

pub const AdminUpdateURLNotReachable: &str = "XMinioAdminUpdateURLNotReachable";

pub const AdminUpdateApplyFailure: &str = "XMinioAdminUpdateApplyFailure";

/// What a proxied request needs from the node it runs on: the proxy endpoints (`rt`) and the context of the request.
pub struct ProxyCtx<'a> {
    pub rt: &'a RuntimeState,
    pub ctx: &'a Ctx,
}

pub async fn proxyRequestByToken(pc: &ProxyCtx<'_>, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, token: &str, returnErr: bool) -> (String, bool, bool) {
    let mut proxied = false;
    let mut success = false;
    let (subToken, nodeIndex) = parseRequestToken(token);
    if nodeIndex >= 0 {
        (proxied, success) = proxyRequestByNodeIndex(pc, w, r, nodeIndex, returnErr).await;
    }
    (subToken, proxied, success)
}

pub fn parseRequestToken(token: &str) -> (String, i32) {
    if token.is_empty() {
        return (token.to_string(), -1);
    }
    let sep = getKeySeparator();
    let Some(i) = token.find(&sep) else {
        return (token.to_string(), -1);
    };
    let Ok(nodeIndex) = token[(i + sep.len())..].parse::<isize>() else { return (token.to_string(), -1) };
    let subToken = token[..i].to_string();
    (subToken, nodeIndex as i32)
}






// Supported Amz date headers.
pub static amzDateHeaders: [&str; 2] = [
    // Do not change this order, x-amz-date value should be
    // validated first.
    "x-amz-date",
    "date",
];

pub static etagRegex: LazyLock<Regex> = LazyLock::new(|| Regex::new("\"*?([^\"]*?)\"*?$").unwrap());

pub const adminAPIVersion: &str = madmin::AdminAPIVersion;

pub async fn proxyRequestByNodeIndex(pc: &ProxyCtx<'_>, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, index: i32, returnErr: bool) -> (bool, bool) {
    let proxied = false;
    let success = false;
    if pc.rt.proxy_endpoints.read().is_empty() {
        return (proxied, success);
    }
    if index < 0 || index as usize >= pc.rt.proxy_endpoints.read().len() {
        return (proxied, success);
    }
    let ep = pc.rt.proxy_endpoints.read()[index as usize].clone();
    if ep.IsLocal {
        return (proxied, success);
    }
    return (true, proxyRequest(pc, w, r, ep, returnErr).await);
}

// IsDocker - returns if the environment s3.lite is running in docker or
// not. The check is a simple file existence check.
//
// https://github.com/moby/moby/blob/master/daemon/initlayer/setup_unix.go
// https://github.com/containers/podman/blob/master/libpod/runtime.go
//
//	"/.dockerenv":        "file",
//	"/run/.containerenv": "file",
pub fn IsDocker() -> bool {
    let mut err: Option<Error> = None;
    for envfile in ["/.dockerenv", "/run/.containerenv"] {
        match std::fs::metadata(envfile) {
            Ok(_) => {
                return true;
            }
            Err(e) => {
                err = Some(e.into());
            }
        }
    }
    if err.as_ref().is_some_and(osIsNotExist) {
        // if none of the files are present we may be running inside
        // CRI-O, Containerd etc..
        // Fallback to our container specific ENVs if they are set.
        return env::IsSet("S3LITE_ACCESS_KEY_FILE");
    }

    // Log error, as we will not propagate it to caller
    internalLogIf(&GlobalContext, err.as_ref(), &[]);

    err.is_none()
}

// IsDCOS returns true if s3.lite is running in DCOS.
pub fn IsDCOS() -> bool {
    // http://mesos.apache.org/documentation/latest/docker-containerizer/
    // Mesos docker containerizer sets this value
    !env::Get("MESOS_CONTAINER_NAME", "").is_empty()
}

// IsKubernetes returns true if s3.lite is running in kubernetes.
pub fn IsKubernetes() -> bool {
    // Kubernetes env used to validate if we are
    // indeed running inside a kubernetes pod
    // is KUBERNETES_SERVICE_HOST
    // https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/kubelet_pods.go#L541
    !env::Get("KUBERNETES_SERVICE_HOST", "").is_empty()
}

// IsBOSH returns true if s3.lite is deployed from a bosh package
pub fn IsBOSH() -> bool {
    // "/var/vcap/bosh" exists in BOSH deployed instance.
    let res = std::fs::metadata("/var/vcap/bosh");
    let err: Option<Error> = res.err().map(std::convert::Into::into);
    if err.as_ref().is_some_and(osIsNotExist) {
        return false;
    }

    // Log error, as we will not propagate it to caller
    internalLogIf(&GlobalContext, err.as_ref(), &[]);

    err.is_none()
}

// s3.lite Helm chart uses DownwardAPIFile to write pod label info to /podinfo/labels
// More info: https://kubernetes.io/docs/tasks/inject-data-application/downward-api-volume-expose-pod-information/#store-pod-fields
// Check if this is Helm package installation and report helm chart version
pub fn getHelmVersion(helmInfoFilePath: &str) -> String {
    // Read the file exists.
    let helmInfoFile = match Open(&RootXlStorageHost::process(), helmInfoFilePath) {
        Ok(f) => f,
        Err(err) => {
            // Log errors and return "" as s3.lite can be deployed
            // without Helm charts as well.
            if !osIsNotExist(&err) {
                let reqInfo = Arc::new(logger::ReqInfo::default());
                reqInfo.AppendTags("helmInfoFilePath", helmInfoFilePath);
                let ctx = logger::SetReqInfo(&GlobalContext, reqInfo);
                internalLogIf(&ctx, Some(&err), &[]);
            }
            return String::new();
        }
    };
    // defer helmInfoFile.Close()
    let scanner = std::io::BufReader::new(helmInfoFile);
    for line in scanner.lines() {
        let Ok(line) = line else { break };
        if line.contains("chart=") {
            let helmChartVersion = line.strip_prefix("chart=").unwrap_or(&line);
            // remove quotes from the chart version
            return helmChartVersion.trim_matches('"').to_string();
        }
    }

    String::new()
}

// IsSourceBuild - returns if this binary is a non-official build from
// source code.
pub fn IsSourceBuild() -> bool {
    let err = srvVersionToReleaseTime(Version).err();
    err.is_some()
}

// IsPCFTile returns if server is running in PCF
pub fn IsPCFTile() -> bool {
    !env::Get("S3LITE_PCF_TILE_VERSION", "").is_empty()
}

pub static getLocksRPC: LazyLock<grid::SingleHandler<grid::MSS, localLockMap>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, localLockMap>(grid::HandlerGetLocks, Arc::new(grid::NewMSS), Arc::new(localLockMap::default)));

pub static getMetricsRPC: LazyLock<grid::SingleHandler<grid::URLValues, grid::JSON<realtimeMetrics>>> = LazyLock::new(|| grid::NewSingleHandler::<grid::URLValues, grid::JSON<realtimeMetrics>>(grid::HandlerGetMetrics, Arc::new(grid::NewURLValues), Arc::new(|| madminRealtimeMetrics.NewJSON())));

pub static getSRMetricsRPC: LazyLock<grid::SingleHandler<grid::MSS, SRMetricsSummary>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, SRMetricsSummary>(grid::HandlerGetSRMetrics, Arc::new(grid::NewMSS), Arc::new(SRMetricsSummary::default)));

pub static getMetacacheListingRPC: LazyLock<grid::SingleHandler<listPathOptions, metacache>> = LazyLock::new(|| grid::NewSingleHandler::<listPathOptions, metacache>(grid::HandlerGetMetacacheListing, Arc::new(listPathOptions::default), Arc::new(metacache::default)));

pub static updateMetacacheListingRPC: LazyLock<grid::SingleHandler<metacache, metacache>> = LazyLock::new(|| grid::NewSingleHandler::<metacache, metacache>(grid::HandlerUpdateMetacacheListing, Arc::new(metacache::default), Arc::new(metacache::default)));

pub static getResourceMetricsRPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, grid::Array<MetricV2>>(grid::HandlerGetResourceMetrics, Arc::new(grid::NewMSS), Arc::new(|| aoMetricsGroup.New())));

pub static getPeerMetricsRPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, grid::Array<MetricV2>>(grid::HandlerGetPeerMetrics, Arc::new(grid::NewMSS), Arc::new(|| aoMetricsGroup.New())));

pub static getPeerBucketMetricsRPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, grid::Array<MetricV2>>(grid::HandlerGetPeerBucketMetrics, Arc::new(grid::NewMSS), Arc::new(|| aoMetricsGroup.New())));

// Request -> Response RPC calls
pub static getLastDayTierStatsRPC: LazyLock<grid::SingleHandler<grid::MSS, DailyAllTierStats>> = LazyLock::new(|| grid::NewSingleHandler::<grid::MSS, DailyAllTierStats>(grid::HandlerGetLastDayTierStats, Arc::new(grid::NewMSS), Arc::new(DailyAllTierStats::default)));

pub static madminRealtimeMetrics: LazyLock<Arc<grid::JSONPool<realtimeMetrics>>> = LazyLock::new(grid::NewJSONPool::<realtimeMetrics>);

// The typed handler definitions whose payload types live in s3lite-types / s3lite-madmin moved to s3lite-rpc-client
// (cmd::peer_rest_client::part_00_handlers, re-exported through the cmd namespace); the ones below name root-only types.
// Types & Wrappers
pub static aoMetricsGroup: LazyLock<Arc<grid::ArrayOf<MetricV2>>> = LazyLock::new(|| grid::NewArrayOf(MetricV2::default));

// srvVersionToReleaseTime - parses a standard official release
// s3.lite version string.
//
// An official binary's version string is the release time formatted
// with RFC3339 (in UTC) - e.g. `2017-09-29T19:16:56Z`
pub fn srvVersionToReleaseTime(version: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(version)?.with_timezone(&Utc))) // time.Parse(time.RFC3339, version)
}

// Grid payload codecs of the service types (the transport crate owns `RoundTripper` but must not name these types).
crate::impl_RoundTripper_msgp!(
    lockRequesterInfo,
    MetricV2,
    SRMetricsSummary,
    DailyAllTierStats,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
crate::impl_RoundTripper_serde!(realtimeMetrics);

pub use s3lite_types::reloc::misc::getURLScheme;

pub static orchestrated: LazyLock<bool> = LazyLock::new(|| IsKubernetes() || IsDocker());
