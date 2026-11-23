use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::constants::KUBERNETES_VERSION_ENDPOINT;
use crate::cmd::admin_handlers::report_anonymizer::ReportAnonymizer;
use crate::cmd::admin_handlers::health_collector::HealthCollector;

/// The Kubernetes version the endpoint answers (the error text when it does not answer).
pub(crate) async fn get_kubernetes_info(dctx: &Ctx, endpoint: &str) -> admin_types::KubernetesInfo {
    let ctx = dctx.clone().child();
    let _cancel = scopeguard::guard((), |_| { ctx.cancel(); });

    let mut ki = admin_types::KubernetesInfo::default();

    // TODO(port): http.NewRequestWithContext / http.Client with globalRemoteTargetTransport
    let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("a client with a timeout");

    let response = match client.get(endpoint).send().await {
        Ok(response) => response,
        Err(err) => {
            ki.error = err.to_string();
            return ki;
        }
    };
    match response.json::<admin_types::KubernetesInfo>().await {
        Ok(info) => ki = info,
        Err(err) => {
            ki.error = err.to_string();
        }
    }
    ki
}

pub(crate) fn fetch_health_info(app: &'static AppState, health_ctx: Ctx, object_api: Arc<dyn ObjectLayer>, query: url::Values, out: (mpsc::Sender<admin_types::HealthInfo>, admin_types::HealthInfo)) {
    let host = app.host_ports();
    let (stream, info) = out;
    let collector = HealthCollector {
        app,
        ctx: health_ctx,
        object_api,
        anonymizer: ReportAnonymizer::new(app, &query),
        query,
        local_node_name: host.node.local_node_name(),
        info,
        stream,
        kubernetes: is_kubernetes().then_some(KUBERNETES_VERSION_ENDPOINT.to_string()),
    };
    tokio::spawn(collector.run());
}

/// How long the health diagnostics may take: ten seconds, or what the `deadline` parameter says.
pub fn health_deadline(raw: &str) -> Result<Duration> {
    if raw.is_empty() {
        return Ok(Duration::from_secs(10));
    }
    s3lite_time::parse_signed_duration(raw).map(|duration| duration.to_std())
}

/// The first message of a health report: only the version and the deployment id.
pub(super) fn initial_health_info(deployment_id: String) -> admin_types::HealthInfo {
    admin_types::HealthInfo {
        time_stamp: Timestamp::now(),
        version: admin_types::HEALTH_INFO_VERSION.to_string(),
        srv: admin_types::SrvHealthInfo { info: admin_types::SrvInfo { deployment_id: deployment_id, ..Default::default() }, ..Default::default() },
        ..Default::default()
    }
}

/// The encoder of the health stream: every report is a line, the filler is a space.
pub fn health_info_frames() -> impl FnMut(Frame<admin_types::HealthInfo>) -> Option<Bytes> {
    move |frame| match frame {
        Frame::Idle => Some(Bytes::from_static(b" ")),
        Frame::Item(info) => json_line(&info).map(Bytes::from),
    }
}

pub(crate) fn get_tls_info(rt: HostPorts<'static>) -> admin_types::TLSInfo {
    let mut tls_info = admin_types::TLSInfo {
        tls_enabled: rt.node.is_tls(),
        certs: Vec::new(),
        ..Default::default()
    };

    if rt.node.is_tls() {
        for der in rt.tls.public_certs().iter() {
            let summary = match s3lite_tlskit::summarize(der) {
                Ok(summary) => summary,
                Err(_) => continue,
            };
            let mut check: u64 = xxh3_64(&summary.issuer_raw);
            // TODO(compile): the public key info and IP addresses are not part of the hash; the Subject DER is.
            check ^= xxh3_64(&summary.subject_raw);
            // We XOR, so order doesn't matter.
            for name in summary.dns_names.iter().chain(summary.email_addresses.iter()).chain(summary.uris.iter()) {
                check ^= xxh3_64(name.as_bytes());
            }
            tls_info.certs.push(admin_types::TLSCert {
                pub_key_algo: summary.public_key_algorithm.clone(),
                signature_algo: summary.signature_algorithm.clone(),
                not_before: summary.not_before,
                not_after: summary.not_after,
                checksum: format!("{:x}", check),
                ..Default::default()
            });
        }
    }
    tls_info
}

pub(crate) fn fetch_lambda_info(notify: &'static NotifyState) -> Vec<HashMap<String, Vec<admin_types::TargetIDStatus>>> {
    let mut lambda_map: HashMap<String, Vec<admin_types::TargetIDStatus>> = HashMap::new();

    for tgt in notify.event_notifier.targets().iter() {
        let mut target_id_status: HashMap<String, admin_types::Status> = HashMap::new();
        let active = tgt.is_active().unwrap_or(false);
        let tgt_id = tgt.id();
        if active {
            target_id_status.insert(tgt_id.id.clone(), admin_types::Status { status: admin_types::ITEM_ONLINE.to_string(), ..Default::default() });
        } else {
            target_id_status.insert(tgt_id.id.clone(), admin_types::Status { status: admin_types::ITEM_OFFLINE.to_string(), ..Default::default() });
        }
        let mut list = lambda_map.get(&tgt_id.name).cloned().unwrap_or_default();
        list.push(target_id_status);
        lambda_map.insert(tgt_id.name.clone(), list);
    }

    let mut notify: Vec<HashMap<String, Vec<admin_types::TargetIDStatus>>> = vec![HashMap::new(); lambda_map.len()];
    let mut counter = 0;
    for (key, value) in lambda_map.iter() {
        let mut statuses: HashMap<String, Vec<admin_types::TargetIDStatus>> = HashMap::new();
        statuses.insert(key.clone(), value.clone());
        notify[counter] = statuses;
        counter += 1;
    }
    notify
}

// fetchKMSStatus fetches KMS-related status information for all instances
pub(crate) async fn fetch_kms_status(cfg: HostPorts<'static>, ctx: &Ctx) -> Vec<admin_types::KMS> {
    let Some(kms) = cfg.kms.kms() else {
        return Vec::new();
    };
    let stat = match kms.status().await {
        Ok(status) => status,
        Err(error) => {
            kms_log_if(ctx, &error, &["failed to fetch KMS status information"]);
            return Vec::new();
        }
    };

    let mut stats: Vec<admin_types::KMS> = Vec::with_capacity(stat.endpoints.len());
    for (endpoint, state) in stat.endpoints.iter() {
        stats.push(admin_types::KMS {
            status: state.to_string(),
            endpoint: endpoint.clone(),
            ..Default::default()
        });
    }
    stats
}

pub(crate) async fn target_status(ctx: &Ctx, target: &dyn logger::Target) -> admin_types::Status {
    if target.is_online(ctx) {
        return admin_types::Status { status: admin_types::ITEM_ONLINE.to_string(), ..Default::default() };
    }
    admin_types::Status { status: admin_types::ITEM_OFFLINE.to_string(), ..Default::default() }
}

// fetchLoggerInfo return log info
pub(crate) async fn fetch_logger_info(ctx: &Ctx) -> (Vec<admin_types::Logger>, Vec<admin_types::Audit>) {
    let mut logger_info: Vec<admin_types::Logger> = Vec::new();
    let mut auditlogger_info: Vec<admin_types::Audit> = Vec::new();
    for tgt in logger::system_targets().iter() {
        if tgt.endpoint() != "" {
            logger_info.push(admin_types::Logger::from([(tgt.string(), target_status(ctx, tgt.as_ref()).await)]));
        }
    }

    for tgt in logger::audit_targets().iter() {
        if tgt.endpoint() != "" {
            auditlogger_info.push(admin_types::Audit::from([(tgt.string(), target_status(ctx, tgt.as_ref()).await)]));
        }
    }

    (logger_info, auditlogger_info)
}
