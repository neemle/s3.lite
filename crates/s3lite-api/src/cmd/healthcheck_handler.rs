//! The health endpoints (`/minio/health/...`): liveness, readiness and the two cluster probes, as axum handlers. They
//! answer with a status and the `x-minio-server-status` / quorum headers; an error carries a JSON description.
use super::rest_kit::{RestReq, json_error, named, set_header, status_reply};
use s3lite_etcd::cmd::DEFAULT_CONTEXT_TIMEOUT;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{
    ApiRequestLimits, AppState, AuthPorts, BucketMetadataRegistry, ConfigStoreAccess, HostPorts,
    KmsAccess, SrDepsPorts, buckets, cfg, get_api_error, host, iam, infra, tele, to_api_error,
};
use s3lite_types::reloc::api_errors::{APIError, ERR_BUSY};
use s3lite_types::reloc::erasure::HealthOptions;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::http as xhttp;
use crate::internal::kms;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::response::Response;
use http::Method;

pub(crate) const UNAVAILABLE: &str = "offline";

/// The reply of a probe that failed with an API error: HEAD carries the status only.
fn failed(rest_request: &RestReq, error: APIError) -> Response {
    if rest_request.method == Method::HEAD {
        return status_reply(error.http_status_code as u16);
    }
    json_error(&rest_request.ctx, error, rest_request.uri.path())
}

/// The object layer, once the server, the bucket metadata and IAM are initialized; else the 503 that says what is
/// missing.
pub fn check_health(buckets: &BucketsState, iam: &IamState, infra: &InfraState) -> std::result::Result<Arc<dyn ObjectLayer>, Response> {
    let not_ready = |status: &str| {
        let mut resp = status_reply(503);
        set_header(&mut resp, xhttp::SRV_SERVER_STATUS, status);
        Err(resp)
    };
    let Some(obj_layer) = infra.object_layer() else {
        return not_ready(UNAVAILABLE);
    };
    // a nil sys (Go: nil receiver) is not initialized
    if !buckets.bucket_metadata_sys.read().as_ref().is_some_and(|sys| sys.initialized()) {
        return not_ready("bucket-metadata-offline");
    }
    if !iam.iam_sys.read().as_ref().is_some_and(|sys| sys.initialized()) {
        return not_ready("iam-offline");
    }
    Ok(obj_layer)
}

fn health_options(rest_request: &RestReq) -> HealthOptions {
    HealthOptions { maintenance: rest_request.form("maintenance") == "true", deployment_type: rest_request.form("deployment-type"), ..Default::default() }
}

/// The answer of a cluster probe: 200 when healthy; else 503, or 412 when the probe is a maintenance check (the
/// orchestrator asks whether the server can be taken down).
fn cluster_answer(healthy: bool, maintenance: bool) -> Response {
    match (healthy, maintenance) {
        (true, _) => status_reply(200),
        (false, true) => status_reply(412),
        (false, false) => status_reply(503),
    }
}

fn cluster_headers(resp: &mut Response, quorum_header: &str, quorum: i32, using_defaults: bool, healing_drives: i32) {
    set_header(resp, quorum_header, &quorum.to_string());
    set_header(resp, xhttp::SRV_STORAGE_CLASS_DEFAULTS, &using_defaults.to_string());
    // return how many drives are being healed if any
    if healing_drives > 0 {
        set_header(resp, xhttp::SRV_HEALING_DRIVES, &healing_drives.to_string());
    }
}

// ClusterCheckHandler returns if the server is ready for requests.
pub(crate) async fn cluster_check_handler(app: &AppState, rest_request: RestReq) -> Response {
    let host = app.host_ports();
    let obj_layer = match check_health(&app.buckets, &app.iam, &app.infra) {
        Ok(object_layer) => object_layer,
        Err(resp) => return named("health.Cluster", resp),
    };
    let ctx = rest_request.ctx.with_timeout(host.api.snapshot().get_cluster_deadline());
    let options = health_options(&rest_request);
    let result = obj_layer.health(&ctx, options.clone()).await;
    ctx.cancel();
    let mut resp = cluster_answer(result.healthy, options.maintenance);
    cluster_headers(&mut resp, xhttp::SRV_WRITE_QUORUM, result.write_quorum as i32, result.using_defaults, result.healing_drives as i32);
    named("health.Cluster", resp)
}

// ClusterReadCheckHandler returns if the server is ready for read requests.
pub(crate) async fn cluster_read_check_handler(app: &AppState, rest_request: RestReq) -> Response {
    let host = app.host_ports();
    let obj_layer = match check_health(&app.buckets, &app.iam, &app.infra) {
        Ok(object_layer) => object_layer,
        Err(resp) => return named("health.ClusterRead", resp),
    };
    let ctx = rest_request.ctx.with_timeout(host.api.snapshot().get_cluster_deadline());
    let options = health_options(&rest_request);
    let result = obj_layer.health(&ctx, options.clone()).await;
    ctx.cancel();
    let mut resp = cluster_answer(result.healthy_read, options.maintenance);
    cluster_headers(&mut resp, xhttp::SRV_READ_QUORUM, result.read_quorum as i32, result.using_defaults, result.healing_drives as i32);
    named("health.ClusterRead", resp)
}

/// 503 when the request queue is over capacity.
fn busy(cfg: HostPorts<'_>, tele: &TeleState, rest_request: &RestReq) -> Option<Response> {
    ((tele.http_stats.load_requests_in_queue() as isize) > cfg.api.snapshot().get_requests_pool_capacity()).then(|| failed(rest_request, get_api_error(ERR_BUSY)))
}

/// A reply that says the server is not initialized yet (the probes still answer).
fn flag_offline(infra: &InfraState, mut resp: Response) -> Response {
    if infra.object_layer().is_none() {
        set_header(&mut resp, xhttp::SRV_SERVER_STATUS, UNAVAILABLE);
    }
    resp
}

/// Whether the dependencies the server is configured with answer: KMS and etcd.
async fn dependencies_ready(cfg: HostPorts<'_>, rest_request: &RestReq) -> std::result::Result<(), Response> {
    let gkms = cfg.kms.kms();
    if let Some(gkms) = gkms {
        let ctx = rest_request.ctx.with_timeout(Duration::from_secs(60));
        let request = &mut kms::GenerateKeyRequest { associated_data: kms::Context::from([("healthcheck".to_string(), String::new())]), ..Default::default() };
        let res = gkms.generate_key(request).await;
        ctx.cancel();
        if let Err(error) = res {
            return Err(failed(rest_request, to_api_error(&rest_request.ctx, &error)));
        }
    }
    let etcd_client = cfg.etcd.etcd_client().clone();
    if let Some(etcd_client) = etcd_client {
        // Borrowed from https://github.com/etcd-io/etcd/blob/main/etcdctl/ctlv3/command/ep_command.go#L118
        let ctx = rest_request.ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let res = etcd_client.get("health").await;
        ctx.cancel();
        if let Err(error) = res {
            return Err(failed(rest_request, to_api_error(&rest_request.ctx, &error)));
        }
    }
    Ok(())
}

// ReadinessCheckHandler checks whether s3.lite is up and ready to serve requests.
// It also checks whether the KMS is available and whether etcd is reachable, if configured.
pub(crate) async fn readiness_check_handler(app: &AppState, rest_request: RestReq) -> Response {
    let resp = if rest_request.header(xhttp::SRV_PEER_CALL) != "" {
        status_reply(200)
    } else if let Some(resp) = busy(app.host_ports(), &app.tele, &rest_request) {
        resp
    } else {
        dependencies_ready(app.host_ports(), &rest_request).await.map_or_else(|resp| resp, |()| status_reply(200))
    };
    named("health.Readiness", flag_offline(&app.infra, resp))
}

// LivenessCheckHandler checks whether s3.lite is up. It differs from the readiness handler since a failing liveness
// check causes pod restarts in K8S environments. Therefore, it does not contact external systems.
pub(crate) async fn liveness_check_handler(app: &AppState, rest_request: RestReq) -> Response {
    let resp = if rest_request.header(xhttp::SRV_PEER_CALL) != "" { status_reply(200) } else { busy(app.host_ports(), &app.tele, &rest_request).unwrap_or_else(|| status_reply(200)) };
    named("health.Liveness", flag_offline(&app.infra, resp))
}
