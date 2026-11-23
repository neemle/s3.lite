use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::groups;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{BucketPolicyQueries, cfg, host};
use s3lite_service_core::cmd::hub_ports::{ClusterStorageInfo, PoolInventory, RequestAuthorization};
use s3lite_sysio::disk;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_types::reloc::api_errors::APIError;
use crate::cmd::AppState;
use crate::cmd::AuthCtx;
use s3lite_rpc_proto::cmd::AuthTokenError;
use crate::cmd::DISK_NAMESPACE;
use crate::cmd::ReqHead;
use anyhow::Result;
use crate::cmd::SRV_NAMESPACE;
use crate::cmd::SampleFamily;
use crate::cmd::get_condition_values;
use crate::cmd::get_local_server_property;
use crate::cmd::get_online_offline_disks_stats;
use crate::cmd::get_total_capacity;
use crate::cmd::get_total_capacity_free;
use crate::cmd::get_total_usable_capacity;
use crate::cmd::get_total_usable_capacity_free;
use crate::cmd::to_admin_api_err;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use s3lite_promkit as prom;

// collects storage metrics for s3.lite server in Prometheus specific format
// and sends to given channel
pub fn storage_metrics_prometheus(app: &AppState, out: &mut Vec<prom::Sample>) {
    let host = app.host_ports();
    let obj_layer = app.infra.object_layer();
    // Service not initialized yet
    let Some(obj_layer) = obj_layer else { return };

    let server = s3lite_rt::block_on(get_local_server_property(
        app,
        host.node.endpoints(),
        Some(host.node.local_node_name().as_str()),
        true,
    ));

    let (online_disks, offline_disks) = get_online_offline_disks_stats(&server.disks);
    let total_disks = offline_disks.merge(&online_disks);

    // Report total capacity
    out.push(SampleFamily::new(SRV_NAMESPACE, "capacity_raw", "total", "Total capacity online in current s3.lite server instance").gauge(get_total_capacity(&server.disks) as f64, &[]));

    // Report total capacity free
    out.push(SampleFamily::new(SRV_NAMESPACE, "capacity_raw_free", "total", "Total free capacity online in current s3.lite server instance").gauge(get_total_capacity_free(&server.disks) as f64, &[]));

    let sinfo = s3lite_rt::block_on(obj_layer.storage_info(&GLOBAL_CONTEXT, true));

    // Report total usable capacity
    out.push(SampleFamily::new(SRV_NAMESPACE, "capacity_usable", "total", "Total usable capacity online in current s3.lite server instance").gauge(get_total_usable_capacity(&server.disks, &sinfo) as f64, &[]));

    // Report total usable capacity free
    out.push(SampleFamily::new(SRV_NAMESPACE, "capacity_usable_free", "total", "Total free usable capacity online in current s3.lite server instance").gauge(get_total_usable_capacity_free(&server.disks, &sinfo) as f64, &[]));

    // s3.lite Offline Disks per node
    out.push(SampleFamily::new(SRV_NAMESPACE, "disks", "offline", "Total number of offline drives in current s3.lite server instance").gauge(offline_disks.sum() as f64, &[]));

    // s3.lite Total Disks per node
    out.push(SampleFamily::new(SRV_NAMESPACE, "drives", "total", "Total number of drives for current s3.lite server instance").gauge(total_disks.sum() as f64, &[]));

    for disk in &server.disks {
        // Total disk usage by the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "used", "Total disk storage used on the drive").labelled(&["disk"]).gauge(disk.used_space as f64, &[&disk.drive_path]));

        // Total available space in the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "available", "Total available space left on the drive").labelled(&["disk"]).gauge(disk.available_space as f64, &[&disk.drive_path]));

        // Total storage space of the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "total", "Total space on the drive").labelled(&["disk"]).gauge(disk.total_space as f64, &[&disk.drive_path]));
    }
}

/// The legacy endpoint serves the default registry: init_metrics registered the server collector, the request duration
/// histogram and the version info there, the registry adds the process collector.
pub fn metrics_legacy_scrape() -> Result<Vec<u8>> {
    let mfs = s3lite_rt::blocking(|| prom::prometheus::default_registry().gather());
    Ok(prom::encode_text(&mfs)?)
}

/// The content type of the Prometheus text exposition.
pub const METRICS_CONTENT_TYPE: &str = prom::TEXT_CONTENT_TYPE;

/// Whether the request carries a bearer token that a metrics scrape may use: the token must be a prometheus token of
/// a user that IAM allows to scrape. The error is the answer to give.
pub async fn metrics_authorize(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead) -> std::result::Result<(), APIError> {
    let denied = || to_admin_api_err(ctx, anyhow::Error::new(AuthTokenError::Authentication));
    let (claims, groups, owner) = auth.iam.request_auth.metrics_request_authenticate(auth, ctx, request_head).await.map_err(|_| denied())?;
    let Some(claims) = claims.filter(|token_claims| crate::cmd::issuer_is(&token_claims.map_claims, "prometheus")) else {
        return Err(denied());
    };
    let cred = auth::Credentials {
        access_key: claims.access_key.clone(),
        claims: claims.map().into_iter().collect(),
        groups: groups,
        ..Default::default()
    };
    // For authenticated users apply IAM policy.
    let allowed = auth.iam
        .iam_sys
        .is_allowed(policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: policy::Action::from(policy::PROMETHEUS_ADMIN_ACTION),
            condition_values: get_condition_values(auth.iam, request_head, "", &cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            ..Default::default()
        })
        .await;
    if allowed { Ok(()) } else { Err(denied()) }
}

#[cfg(test)]
mod tests;
