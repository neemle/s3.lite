use s3lite_urlkit as url;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::set;
use crate::internal::config;
use crate::pkg::ellipses;
use anyhow::anyhow;
use crate::cmd::endpoint::{EndpointCtx, EndpointServerPools, PoolEndpoints, create_pool_endpoints};
use crate::cmd::setup_type::SetupType;
use crate::reloc::layout::{DisksLayout, PoolDisksLayout, ServerCtxt};
use crate::cmd::endpoint_ellipses::ellipses_node::EllipsesNode;
use crate::cmd::endpoint_ellipses::endpoints_list_ext::EndpointsListExt;

pub(crate) type EndpointsList = Vec<EllipsesNode>;

impl EndpointsListExt for EndpointsList {
    fn add(&mut self, arg: &str) -> Result<()> {
        let url = url::parse_text(arg)?;
        let mut found = false;
        let list = self;
        for i in 0..list.len() {
            if list[i].node_name == url.host {
                list[i].disks.push(url.string());
                found = true;
                break;
            }
        }
        if !found {
            list.push(EllipsesNode { node_name: url.host.clone(), disks: vec![url.string()] });
        }
        Ok(())
    }
}
