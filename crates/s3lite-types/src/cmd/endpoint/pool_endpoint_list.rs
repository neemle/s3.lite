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
use crate::cmd::endpoint::endpoint_endpoints::{is_assumed_local_pool_endpoint, unify_locality_per_host, wrap_unable_to_resolve_dns};
use crate::cmd::endpoint::endpoints::Endpoints;
use crate::cmd::endpoint::locality_resolver::LocalityResolver;

// PoolEndpointList is a temporary type to holds the list of endpoints
#[derive(Clone, Default)]
pub(crate) struct PoolEndpointList(pub Vec<Endpoints>);

impl Deref for PoolEndpointList {
    type Target = Vec<Endpoints>;
    fn deref(&self) -> &Vec<Endpoints> {
        &self.0
    }
}

impl DerefMut for PoolEndpointList {
    fn deref_mut(&mut self) -> &mut Vec<Endpoints> {
        &mut self.0
    }
}

impl PoolEndpointList {
// UpdateIsLocal - resolves all hosts and discovers which are local
    pub(crate) fn update_is_local(&mut self, server: &EndpointCtx, tick_period: Duration) -> Result<()> {
        let ep_count: usize = self.iter().map(|endpoints| endpoints.len()).sum();

        // map[Endpoint]bool: in Go the key includes the *url.URL pointer, i.e. it identifies
        // one endpoint instance; keyed here by its (pool, endpoint) position.
        let mut resolved_list: HashSet<(usize, usize)> = HashSet::new();

        // keepAliveTicker := time.NewTicker(tickPeriod)
        let mut resolver = LocalityResolver::new(server, tick_period);
        while !resolver.found_local && (resolver.eps_resolved != ep_count) {
            // Break if the local endpoint is found already Or all the endpoints are resolved.
            resolver.fail_if_interrupted()?;
            for i in 0..self.len() {
                self.resolve_pool(i, &mut resolver, &mut resolved_list)?;

                // Wait for the tick, if the there exist a local endpoint in discovery.
                // Non docker/kubernetes environment we do not need to wait.
                resolver.wait_for_tick_unless_local_found();
            }
        }

        // On Kubernetes/Docker setups DNS resolves inappropriately sometimes
        // where there are situations same endpoints with multiple disks
        // come online indicating either one of them is local and some
        // of them are not local. This situation can never happen and
        // its only a possibility in orchestrated deployments with dynamic
        // DNS. Following code ensures that we treat if one of the endpoint
        // says its local for a given host - it is true for all endpoints
        // for the same host. Following code ensures that this assumption
        // is true and it works in all scenarios and it is safe to assume
        // for a given host.
        for endpoints in self.iter_mut() {
            unify_locality_per_host(endpoints);
        }

        Ok(())
    }

// resolvePool - one resolution pass over the not yet resolved endpoints of pool `i`.
    fn resolve_pool(
        &mut self,
        i: usize,
        resolver: &mut LocalityResolver,
        resolved_list: &mut HashSet<(usize, usize)>,
    ) -> Result<()> {
        for j in 0..self[i].len() {
            if resolved_list.contains(&(i, j)) {
                // Continue if host is already resolved.
                continue;
            }

            let assume_local = is_assumed_local_pool_endpoint(resolver.srv, &self[i][j]);
            if resolver.resolve(&mut self[i][j], assume_local, wrap_unable_to_resolve_dns)? {
                resolved_list.insert((i, j));
            }
        }
        Ok(())
    }
}
