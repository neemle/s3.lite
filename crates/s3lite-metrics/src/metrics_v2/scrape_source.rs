use crate::cmd::TeleState;
use s3lite_service_core::cmd::ErrorCodeMapExt;
use s3lite_promkit as prom;
use std::sync::Arc;
use s3lite_types::reloc::api_errors::{APIError, ERROR_CODES, ERR_INTERNAL_ERROR, ERR_SERVER_NOT_INITIALIZED};
use crate::metrics_v2::sample_slot::SampleSlot;

/// A scrape endpoint of the v2 metrics: the samples of one collector, optionally merged with the families of a registry.
pub struct ScrapeSource {
    pub(super) tele: &'static TeleState,
    pub(super) slot: SampleSlot,
    pub(super) extra: Option<Arc<prom::Registry>>,
    /// The name of the endpoint in traces.
    pub func_name: &'static str,
}

impl ScrapeSource {
/// The Prometheus text exposition of the source: `ErrServerNotInitialized` until the collector exists.
    pub async fn scrape(&self) -> std::result::Result<Vec<u8>, APIError> {
        let Some(source) = (self.slot)(self.tele) else {
            return Err(ERROR_CODES.to_api_err(ERR_SERVER_NOT_INITIALIZED));
        };
        let mut lists = vec![prom::families(source.samples().await)];
        if let Some(reg) = &self.extra {
            lists.push(prom::Gather::gather(&**reg));
        }
        prom::encode_text(&prom::merge(lists)).map_err(|_| ERROR_CODES.to_api_err(ERR_INTERNAL_ERROR))
    }
}
