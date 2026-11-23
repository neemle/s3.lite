//! PORT OF go-src/internal/rest/client.go (512 lines)

#![warn(unused_must_use)]

mod constants;
mod nop_closer;
mod no_body;
mod request_body;
mod http_request;
mod http_response;
mod round_tripper;
mod http_client;
mod host_port;
mod network_error;
mod client;
mod rest_error;
mod resp_body_monitor;
mod rest_call;

pub(crate) use constants::{CLOSED, LOG_SUBSYS, OFFLINE, ONLINE};
pub use constants::{DEFAULT_TIMEOUT, ERR_CLIENT_CLOSED};
pub use nop_closer::NopCloser;
pub(crate) use no_body::NoBody;
pub use request_body::RequestBody;
pub use http_request::HttpRequest;
pub use http_response::HttpResponse;
pub use round_tripper::RoundTripper;
pub(crate) use http_client::HttpClient;
pub use host_port::{exponential_backoff_wait, new_client};
pub use network_error::NetworkError;
pub use client::Client;
pub use rest_error::RestError;
pub(crate) use resp_body_monitor::RespBodyMonitor;
pub use rest_call::RestCall;

use constants::{STATUS_OK, STATUS_PRECONDITION_FAILED};
use host_port::{attach_body, host_with_port, join_path, probe_health, unix_nano, url_values_encode};
