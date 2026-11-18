//! PORT OF go-src/cmd/net.go (379 lines)
#![warn(unused_must_use)]
use super::*;

use crate::domain::kernel::net;

// Pure host/IP helpers (moved down into the kernel `hostaddr`, W3 relocation R1).
pub use crate::domain::kernel::hostaddr::{ip_to4, is_host_ip, sort_i_ps};
// Local-address helpers (moved down into s3lite-types, W3 relocation R1).
pub use s3lite_types::reloc::hostnet::*;

pub fn get_api_endpoints(app: &AppState) -> Vec<String> {
    if app.rt.srv_endpoint.read().as_str() != "" {
        return vec![app.rt.srv_endpoint.read().clone()];
    }
    let ip_list: Vec<String> = if app.rt.srv_host.read().as_str() == "" {
        let mut l = sort_i_ps(LOCAL_IP4.to_slice());
        l.extend(LOCAL_IP6.to_slice());
        l
    } else {
        vec![app.rt.srv_host.read().clone()]
    };

    let mut api_endpoints: Vec<String> = Vec::with_capacity(ip_list.len());
    for ip in &ip_list {
        api_endpoints.push(get_url_scheme(app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &app.rt.srv_port.read()));
    }

    api_endpoints
}
