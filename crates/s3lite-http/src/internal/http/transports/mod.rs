//! PORT OF go-src/internal/http/transports.go (203 lines)

#![warn(unused_must_use)]

mod x509_cert_pool;
mod transport;
mod constants;
mod conn_settings;
mod ua_transport;
mod user_host;
mod hyper_client;
mod pool_inner;
mod transport_pool;
mod sent_signal;
mod transport_conn;
mod transport_conn_settings;
mod transport_connector;
mod rest_adapter;

pub(crate) use x509_cert_pool::X509CertPool;
pub use transport::Transport;
pub(crate) use constants::TLS_CLIENT_SESSION_CACHE_SIZE;
pub use constants::{READ_BUFFER_SIZE, WRITE_BUFFER_SIZE};
pub use conn_settings::ConnSettings;
pub(crate) use ua_transport::UaTransport;
pub use user_host::with_user_agent;
pub(crate) use transport_conn::TransportConn;
pub(crate) use transport_connector::TransportConnector;
pub use rest_adapter::RestAdapter;
pub use s3lite_kernel::domain::kernel::roundtrip::async_reader_body;
pub use s3lite_kernel::domain::kernel::roundtrip::body_reader;
pub use s3lite_kernel::domain::kernel::roundtrip::collect_response;
pub use s3lite_kernel::domain::kernel::roundtrip::empty_body;
pub use s3lite_kernel::domain::kernel::roundtrip::full_body;
pub use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
pub use s3lite_kernel::domain::kernel::roundtrip::round_trip_ctx;
pub use s3lite_kernel::domain::kernel::roundtrip::DEFAULT_TRANSPORT;
pub use s3lite_kernel::domain::kernel::roundtrip::HttpRequest;
pub use s3lite_kernel::domain::kernel::roundtrip::HttpResponse;
pub use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;

use user_host::{bare_host, is_loopback_host, proxy_tunnel, reader_body, transport_error};
use hyper_client::{HyperClient};
use pool_inner::{PoolInner};
use transport_pool::{TransportPool};
use sent_signal::{SentSignal};
use transport_conn_settings::{TransportConnSettings};
