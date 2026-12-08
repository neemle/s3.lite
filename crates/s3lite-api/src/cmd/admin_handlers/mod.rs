//! PORT OF go-src/cmd/admin-handlers.go (3555 lines)

#![warn(unused_must_use)]

mod constants;
pub(crate) mod params_heal;
pub(crate) mod object_perf;
pub(crate) mod info_fetch;
mod admin_api_handlers;
mod perf_status_handlers;
mod service_peer_result;
mod service_result;
mod metrics_params;
mod metrics_stream;
mod lock_table;
mod heal_init_params;
mod heal_resp;
mod heal_stream;
mod perf_lock;
mod object_speed_params;
mod data_usage_summary;
mod object_layer_info;
mod report_anonymizer;
mod health_collector;
mod host_anonymizer;

pub(crate) use constants::KUBERNETES_VERSION_ENDPOINT;
#[cfg(test)]
pub(crate) use constants::{server_command, HEALTH_DATA_TYPE_SRV_CONFIG, HEALTH_DATA_TYPE_SRV_INFO};
pub(crate) use params_heal::{erasure_server_pools, lri_to_lock_entry};
pub use params_heal::{
    drive_speed_test_opts, extract_heal_init_params, net_perf_duration, parse_metrics_params,
    parse_top_locks_count, peer_service_result, service_action_signal, top_lock_entries,
};
pub(crate) use object_perf::{get_pools_info, get_server_info, should_trace};
pub use object_perf::{console_log_kind, extract_trace_options};
pub use info_fetch::{health_deadline, health_info_frames};
pub use service_peer_result::ServicePeerResult;
pub(crate) use service_result::ServiceResult;
pub use metrics_params::MetricsParams;
pub(crate) use metrics_stream::MetricsStream;
pub use heal_init_params::HealInitParams;
pub use heal_resp::HealResp;
pub(crate) use heal_stream::HealStream;
pub(crate) use perf_lock::PerfLock;
pub use object_speed_params::ObjectSpeedParams;
pub(crate) use report_anonymizer::ReportAnonymizer;
pub(crate) use health_collector::HealthCollector;
pub(crate) use host_anonymizer::HostAnonymizer;

