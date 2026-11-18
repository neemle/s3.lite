//! PORT OF go-src/cmd/net.go (379 lines)
#![warn(unused_must_use)]
use super::*;

use crate::domain::kernel::net;

// Pure host/IP helpers (moved down into the kernel `hostaddr`, W3 relocation R1).
pub use crate::domain::kernel::hostaddr::{ipTo4, isHostIP, sortIPs};
// Local-address helpers (moved down into s3lite-types, W3 relocation R1).
pub use s3lite_types::reloc::hostnet::*;

pub fn getAPIEndpoints(app: &AppState) -> Vec<String> {
    if app.rt.srv_endpoint.read().as_str() != "" {
        return vec![app.rt.srv_endpoint.read().clone()];
    }
    let ipList: Vec<String> = if app.rt.srv_host.read().as_str() == "" {
        let mut l = sortIPs(localIP4.ToSlice());
        l.extend(localIP6.ToSlice());
        l
    } else {
        vec![app.rt.srv_host.read().clone()]
    };

    let mut apiEndpoints: Vec<String> = Vec::with_capacity(ipList.len());
    for ip in &ipList {
        apiEndpoints.push(getURLScheme(app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &app.rt.srv_port.read()));
    }

    apiEndpoints
}
