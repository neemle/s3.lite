//! PORT OF go-src/cmd/admin-handlers.go (3555 lines)

#![warn(unused_must_use)]

mod constants;
mod params_heal;
mod object_perf;
mod info_fetch;
mod admin_api_handlers;
mod admin_api_handlers_2;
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

pub(crate) use constants::{
    ANONYMIZE_PARAM, ANONYMIZE_STRICT, KUBERNETES_VERSION_ENDPOINT, MAX_HEAL_BODY_SIZE,
    MGMT_BUCKET, MGMT_CLIENT_TOKEN, MGMT_FORCE_START, MGMT_FORCE_STOP, MGMT_PREFIX,
};
pub(crate) use params_heal::{
    erasure_server_pools, get_aggregated_background_heal_state, heal_state_of_cluster,
    is_allowed_rw_access, lri_to_lock_entry, object_speed_frames, signal_after_reply,
};
pub use params_heal::{
    drive_speed_test_opts, extract_heal_init_params, net_perf_duration, parse_metrics_params,
    parse_top_locks_count, peer_service_result, service_action_signal, top_lock_entries,
};
pub(crate) use object_perf::{
    cleanup_object_perf_bucket, delete_object_perf_bucket, drive_speed_frames, get_pools_info,
    get_server_info, make_object_perf_bucket, should_trace, spawn_console_encoder,
    validate_obj_perf_options,
};
pub use object_perf::{console_log_kind, extract_trace_options};
pub(crate) use info_fetch::{
    fetch_health_info, fetch_kms_status, fetch_lambda_info, fetch_logger_info,
    get_kubernetes_info, get_tls_info, target_status,
};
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

use constants::{HEAL_KEEP_ALIVE, OPERATION_TIMEOUT, POOL_ARGUMENT, SERVER_COMMAND, SPEED_TEST_BEAT, STATUS_FORBIDDEN, STATUS_INSUFFICIENT_STORAGE};
use params_heal::{force_unlock_lockers};
use info_fetch::{initial_health_info};
use lock_table::{LockTable};
use data_usage_summary::{DataUsageSummary};
use object_layer_info::{ObjectLayerInfo};
