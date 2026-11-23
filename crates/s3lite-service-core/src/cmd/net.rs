//! PORT OF go-src/cmd/net.go (379 lines)
#![warn(unused_must_use)]
use crate::cmd::app_state::rt;
use s3lite_host_ports::host::HostPorts;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_types::reloc::hostnet::{LOCAL_IP4, LOCAL_IP6};
use s3lite_types::reloc::misc::get_url_scheme;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use crate::domain::kernel::net;

// Pure host/IP helpers (moved down into the kernel `hostaddr`, W3 relocation R1).
pub use crate::domain::kernel::hostaddr::{ip_to4, is_host_ip, sort_i_ps};
// Local-address helpers (moved down into s3lite-types, W3 relocation R1).
pub use s3lite_types::reloc::hostnet::*;

pub fn get_api_endpoints(rt: HostPorts<'_>) -> Vec<String> {
    if rt.node.srv_endpoint().as_str() != "" {
        return vec![rt.node.srv_endpoint()];
    }
    let ip_list: Vec<String> = if rt.node.srv_host().as_str() == "" {
        let mut l = sort_i_ps(LOCAL_IP4.to_slice());
        l.extend(LOCAL_IP6.to_slice());
        l
    } else {
        vec![rt.node.srv_host()]
    };

    let mut api_endpoints: Vec<String> = Vec::with_capacity(ip_list.len());
    for ip in &ip_list {
        api_endpoints.push(get_url_scheme(rt.node.is_tls()) + "://" + &net::join_host_port(ip, &rt.node.srv_port()));
    }

    api_endpoints
}
