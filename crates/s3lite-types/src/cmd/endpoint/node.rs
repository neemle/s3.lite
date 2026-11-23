use crate::cmd::endpoint::env::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::cmd::endpoint::env::EndpointCtx;
use crate::prelude::{Error, Result};
use crate::reloc::hostnet::{LOCAL_IP4, check_local_server_addr, get_host_ip, is_local_host, must_split_host_port};
use s3lite_kernel::domain::kernel::hostaddr::{is_host_ip, sort_i_ps};
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use std::sync::Arc;
use std::ops::{Deref, DerefMut};
use crate::domain::kernel::{net, pathx, units};
use crate::domain::kernel::roundtrip::RoundTripper;
use crate::cmd::subsys_log::{boot_log_once_if, internal_log_if};
use crate::reloc::misc::get_url_scheme;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::{HashMap, HashSet};
use crate::s3_client::pkg::set;
use s3lite_time::Timestamp;
use crate::reloc::layout::PoolDisksLayout;
use std::time::Duration;
use crate::internal::{config, logger, mountinfo};
use crate::cmd::SetupType::{DistErasureSetupType, ErasureSDSetupType, ErasureSetupType};
use crate::cmd::setup_type::SetupType;
use crate::cmd::endpoint::endpoint::Endpoint;

// Node holds information about a node in this cluster
#[derive(Clone, Default)]
pub struct Node {
    pub url: url::URL, // embedded *url.URL
    pub pools: Vec<i64>,
    pub is_local: bool,
    pub grid_host: String,
}

impl Deref for Node {
    type Target = url::URL;
    fn deref(&self) -> &url::URL {
        &self.url
    }
}

impl Node {
// fromEndpoint - the node a (remote or local) endpoint belongs to, without any pool recorded yet.
    pub(super) fn from_endpoint(ep: &Endpoint) -> Node {
        Node {
            is_local: ep.is_local,
            url: url::URL {
                scheme: ep.url.scheme.clone(),
                host: ep.url.host.clone(),
                ..Default::default()
            },
            grid_host: ep.grid_host(),
            ..Default::default()
        }
    }
}
