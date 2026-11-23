//! PORT OF go-src/internal/config/identity/plugin/config.go (514 lines)

#![warn(unused_must_use)]

mod constants;
mod id_plugin;
mod args;
mod service_rtt_minute_stats;
mod metrics_inner;
mod plugin_metrics;
mod auth_n_plugin;
mod plugin_settings;
mod auth_n_success_response;
mod auth_n_error_response;
mod auth_n_response;
mod metrics;

pub use constants::{DEFAULT_KVS, HELP, URL};
pub(crate) use constants::{
    AUTH_TOKEN, DEFAULT_HELP_POSTFIX, ENV_IDENTITY_PLUGIN_AUTH_TOKEN, ENV_IDENTITY_PLUGIN_ROLE_ID,
    ENV_IDENTITY_PLUGIN_ROLE_POLICY, ENV_IDENTITY_PLUGIN_URL, HEALTH_CHECK_INTERVAL,
    HEALTH_CHECK_TIMEOUT, MAX_VALIDITY_DURATION_SECONDS, MIN_VALIDITY_DURATION_SECONDS, ROLE_ID,
    ROLE_POLICY,
};
pub use id_plugin::{enabled, lookup_config, new};
pub use args::Args;
pub(crate) use service_rtt_minute_stats::ServiceRTTMinuteStats;
pub(crate) use metrics_inner::MetricsInner;
pub use plugin_metrics::PluginMetrics;
pub use auth_n_plugin::AuthNPlugin;
pub use auth_n_success_response::AuthNSuccessResponse;
pub use auth_n_error_response::AuthNErrorResponse;
pub use auth_n_response::AuthNResponse;
pub use metrics::Metrics;

use id_plugin::{success_of};
use plugin_settings::{PluginSettings};
