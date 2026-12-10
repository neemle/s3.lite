use crate::cmd::{HostPorts, cfg_http_client, global_root_cert_store};
use crate::internal::http::TlsConfig;
use s3lite_notify::internal::config::notify::NotifyTransport;

#[cfg(test)]
#[path = "notify_transport_tests.rs"]
mod tests;

pub(crate) fn notify_transport(host: HostPorts<'_>) -> NotifyTransport {
    let root_c_as = global_root_cert_store(host).map(|store| (*store).clone());
    NotifyTransport { client: cfg_http_client(host), tls: TlsConfig { root_c_as, ..Default::default() } }
}
