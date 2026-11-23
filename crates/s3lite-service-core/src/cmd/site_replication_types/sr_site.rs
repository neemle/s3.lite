use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::site_replication_types::constants::SITE_RESYNC_PREFIX;
use crate::cmd::site_replication_types::sr_deps::SrDeps;
use crate::cmd::site_replication_types::site_resync_metrics::SiteResyncMetrics;
use crate::cmd::site_replication_types::site_resync_metrics_state::SiteResyncMetricsState;

pub fn sr_cause(error: impl Into<anyhow::Error>) -> Arc<anyhow::Error> {
    Arc::new(error.into())
}

pub fn get_sr_resync_file_path(deployment_id: &str) -> String {
    path_join(&[SITE_RESYNC_PREFIX, &format!("{deployment_id}.meta")])
}

pub fn time_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

// ---- more local helpers for Go stdlib bits (errors.Unwrap, encoding/xml, time.IsZero, net/url Host) ----
pub fn xml_marshal<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    Ok(quick_xml::se::to_string(value)?.into_bytes())
}

pub fn get_site_client(deps: SrDeps, endpoint: &str, access_key: &str, secret_key: &str) -> Result<SiteClient> {
    let ep_url = url::Url::parse(endpoint)?;
    if deps.repl.bucket_target_sys.is_offline(&ep_url) {
        return Err(RemoteTargetConnectionErr {
            endpoint: ep_url.to_string(),
            err: Some(anyhow!("remote target is offline for endpoint {ep_url}").into()), ..Default::default()
        }
        .into());
    }
    SiteClient::dial(deps, ep_url.scheme(), &site_url_host(&ep_url), access_key, secret_key)
}

pub fn site_url_host(endpoint: &url::Url) -> String {
    let host = endpoint.host_str().unwrap_or("");
    endpoint.port().map_or_else(|| host.to_string(), |port| format!("{host}:{port}"))
}

pub fn new_site_resync_metrics(replication: &'static ReplState, infra: &'static InfraState, ctx: &Ctx) -> Arc<SiteResyncMetrics> {
    let metrics = Arc::new(SiteResyncMetrics {
        repl: replication,
        infra,
        rw_mutex: PLRwLock::new(SiteResyncMetricsState {
            resync_status: HashMap::new(),
            peer_resync_map: HashMap::new(),
        }),
    });
    let (saver, saver_ctx) = (metrics.clone(), ctx.clone());
    tokio::spawn(async move { saver.save(&saver_ctx).await });
    let (loader, loader_ctx) = (metrics.clone(), ctx.clone());
    tokio::spawn(async move { loader.init(&loader_ctx).await });
    metrics
}
