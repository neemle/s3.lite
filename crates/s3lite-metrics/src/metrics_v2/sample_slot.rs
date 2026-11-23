use crate::cmd::TeleState;
use s3lite_promkit as prom;
use std::sync::Arc;

// A scrape handler is built when the router is registered, which can be before the collectors exist (`init_metrics_v2` /
// `init_metrics_resource` fill the telemetry slots), so the collector is looked up on every scrape; until it exists the
// scrape is answered 503 ServerNotInitialized instead of unwrapping an empty slot at registration.
pub type SampleSlot = fn(&TeleState) -> Option<Arc<dyn prom::SampleSource>>;
