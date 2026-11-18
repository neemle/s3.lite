//! The health endpoints (`/minio/health/...`): liveness, readiness and the two cluster probes, as axum handlers. They
//! answer with a status and the `x-minio-server-status` / quorum headers; an error carries a JSON description.
use super::rest_kit::{RestReq, json_error, named, set_header, status_reply};
use super::*;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::prelude::*;
use axum::response::Response;
use http::Method;

pub const unavailable: &str = "offline";

/// The reply of a probe that failed with an API error: HEAD carries the status only.
fn failed(r: &RestReq, err: APIError) -> Response {
    if r.method == Method::HEAD {
        return status_reply(err.HTTPStatusCode as u16);
    }
    json_error(&r.ctx, err, r.uri.path())
}

/// The object layer, once the server, the bucket metadata and IAM are initialized; else the 503 that says what is
/// missing.
pub fn checkHealth(app: &AppState) -> std::result::Result<Arc<dyn ObjectLayer>, Response> {
    let notReady = |status: &str| {
        let mut resp = status_reply(503);
        set_header(&mut resp, xhttp::SrvServerStatus, status);
        Err(resp)
    };
    let Some(objLayer) = app.infra.object_layer() else {
        return notReady(unavailable);
    };
    // a nil sys (Go: nil receiver) is not initialized
    if !app.buckets.bucket_metadata_sys.read().as_ref().is_some_and(|sys| sys.Initialized()) {
        return notReady("bucket-metadata-offline");
    }
    if !app.iam.iam_sys.read().as_ref().is_some_and(|sys| sys.Initialized()) {
        return notReady("iam-offline");
    }
    Ok(objLayer)
}

fn healthOptions(r: &RestReq) -> HealthOptions {
    HealthOptions { Maintenance: r.form("maintenance") == "true", DeploymentType: r.form("deployment-type"), ..Default::default() }
}

/// The answer of a cluster probe: 200 when healthy; else 503, or 412 when the probe is a maintenance check (the
/// orchestrator asks whether the server can be taken down).
fn clusterAnswer(healthy: bool, maintenance: bool) -> Response {
    match (healthy, maintenance) {
        (true, _) => status_reply(200),
        (false, true) => status_reply(412),
        (false, false) => status_reply(503),
    }
}

fn clusterHeaders(resp: &mut Response, quorumHeader: &str, quorum: i32, usingDefaults: bool, healingDrives: i32) {
    set_header(resp, quorumHeader, &quorum.to_string());
    set_header(resp, xhttp::SrvStorageClassDefaults, &usingDefaults.to_string());
    // return how many drives are being healed if any
    if healingDrives > 0 {
        set_header(resp, xhttp::SrvHealingDrives, &healingDrives.to_string());
    }
}

// ClusterCheckHandler returns if the server is ready for requests.
pub(crate) async fn ClusterCheckHandler(app: &AppState, r: RestReq) -> Response {
    let objLayer = match checkHealth(app) {
        Ok(o) => o,
        Err(resp) => return named("health.Cluster", resp),
    };
    let ctx = r.ctx.with_timeout(app.cfg.api_config.getClusterDeadline());
    let opts = healthOptions(&r);
    let result = objLayer.Health(&ctx, opts.clone()).await;
    ctx.cancel();
    let mut resp = clusterAnswer(result.Healthy, opts.Maintenance);
    clusterHeaders(&mut resp, xhttp::SrvWriteQuorum, result.WriteQuorum as i32, result.UsingDefaults, result.HealingDrives as i32);
    named("health.Cluster", resp)
}

// ClusterReadCheckHandler returns if the server is ready for read requests.
pub(crate) async fn ClusterReadCheckHandler(app: &AppState, r: RestReq) -> Response {
    let objLayer = match checkHealth(app) {
        Ok(o) => o,
        Err(resp) => return named("health.ClusterRead", resp),
    };
    let ctx = r.ctx.with_timeout(app.cfg.api_config.getClusterDeadline());
    let opts = healthOptions(&r);
    let result = objLayer.Health(&ctx, opts.clone()).await;
    ctx.cancel();
    let mut resp = clusterAnswer(result.HealthyRead, opts.Maintenance);
    clusterHeaders(&mut resp, xhttp::SrvReadQuorum, result.ReadQuorum as i32, result.UsingDefaults, result.HealingDrives as i32);
    named("health.ClusterRead", resp)
}

/// 503 when the request queue is over capacity.
fn busy(app: &AppState, r: &RestReq) -> Option<Response> {
    ((app.tele.http_stats.loadRequestsInQueue() as isize) > app.cfg.api_config.getRequestsPoolCapacity()).then(|| failed(r, getAPIError(ErrBusy)))
}

/// A reply that says the server is not initialized yet (the probes still answer).
fn flagOffline(app: &AppState, mut resp: Response) -> Response {
    if app.infra.object_layer().is_none() {
        set_header(&mut resp, xhttp::SrvServerStatus, unavailable);
    }
    resp
}

/// Whether the dependencies the server is configured with answer: KMS and etcd.
async fn dependenciesReady(app: &AppState, r: &RestReq) -> std::result::Result<(), Response> {
    let gkms = app.cfg.kms.read().clone();
    if let Some(gkms) = gkms {
        let ctx = r.ctx.with_timeout(Duration::from_secs(60));
        let request = &mut kms::GenerateKeyRequest { AssociatedData: kms::Context::from([("healthcheck".to_string(), String::new())]), ..Default::default() };
        let res = gkms.GenerateKey(request).await;
        ctx.cancel();
        if let Err(err) = res {
            return Err(failed(r, toAPIError(&r.ctx, &err)));
        }
    }
    let etcdClient = app.cfg.etcd_client.read().clone();
    if let Some(etcdClient) = etcdClient {
        // Borrowed from https://github.com/etcd-io/etcd/blob/main/etcdctl/ctlv3/command/ep_command.go#L118
        let ctx = r.ctx.with_timeout(defaultContextTimeout);
        let res = etcdClient.get("health").await;
        ctx.cancel();
        if let Err(err) = res {
            return Err(failed(r, toAPIError(&r.ctx, &err)));
        }
    }
    Ok(())
}

// ReadinessCheckHandler checks whether s3.lite is up and ready to serve requests.
// It also checks whether the KMS is available and whether etcd is reachable, if configured.
pub(crate) async fn ReadinessCheckHandler(app: &AppState, r: RestReq) -> Response {
    let resp = if r.header(xhttp::SrvPeerCall) != "" {
        status_reply(200)
    } else if let Some(resp) = busy(app, &r) {
        resp
    } else {
        dependenciesReady(app, &r).await.map_or_else(|resp| resp, |()| status_reply(200))
    };
    named("health.Readiness", flagOffline(app, resp))
}

// LivenessCheckHandler checks whether s3.lite is up. It differs from the readiness handler since a failing liveness
// check causes pod restarts in K8S environments. Therefore, it does not contact external systems.
pub(crate) async fn LivenessCheckHandler(app: &AppState, r: RestReq) -> Response {
    let resp = if r.header(xhttp::SrvPeerCall) != "" { status_reply(200) } else { busy(app, &r).unwrap_or_else(|| status_reply(200)) };
    named("health.Liveness", flagOffline(app, resp))
}
