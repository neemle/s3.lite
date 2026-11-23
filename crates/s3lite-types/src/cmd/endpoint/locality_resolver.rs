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
use crate::cmd::endpoint::endpoint_endpoints::host_resolve_to_localhost;

// LocalityResolver - the state of one endpoint locality discovery run (UpdateIsLocal).
pub(super) struct LocalityResolver<'a, 'e> {
    pub(super) srv: &'a EndpointCtx<'e>,
    // Mark the starting time
    pub(super) start_time: Timestamp,
    pub(super) tick_period: Duration,
    pub(super) next_tick: std::time::Instant,
    pub(super) eps_resolved: usize,
    pub(super) found_local: bool,
}

impl<'a, 'e> LocalityResolver<'a, 'e> {
pub(super) fn new(server: &'a EndpointCtx<'e>, tick_period: Duration) -> Self {
        Self {
            srv: server,
            start_time: Timestamp::now(),
            tick_period,
            next_tick: std::time::Instant::now() + tick_period,
            eps_resolved: 0,
            found_local: false,
        }
    }

// failIfInterrupted - retry infinitely on Kubernetes and Docker swarm, unless interrupted.
    // This is needed as the remote hosts are sometime
    // not available immediately.
    pub(super) fn fail_if_interrupted(&self) -> Result<()> {
        // select { case <-globalOSSignalCh: ... default: ... }
        if (self.srv.os_signal_pending)() {
            // TODO(port): non-blocking receive from globalOSSignalCh
            return Err(anyhow!("The endpoint resolution got interrupted"));
        }
        Ok(())
    }

// waitForTickUnlessLocalFound - wait for the tick, if the there exist a local endpoint in discovery.
    // Non docker/kubernetes environment we do not need to wait.
    pub(super) fn wait_for_tick_unless_local_found(&mut self) {
        if self.found_local || !self.srv.orchestrated {
            return;
        }
        std::thread::sleep(self.next_tick.saturating_duration_since(std::time::Instant::now())); // <-keepAliveTicker.C
        self.next_tick = std::time::Instant::now() + self.tick_period;
    }

// resolve - tries to find out whether the endpoint is local and records the answer on it.
    // Returns true when the endpoint got resolved, false when it has to be retried later.
    pub(super) fn resolve(
        &mut self,
        endpoint: &mut Endpoint,
        assume_local: bool,
        wrap_error: fn(&Endpoint, Error) -> Error,
    ) -> Result<bool> {
        let found = if assume_local { Some(true) } else { self.lookup_is_local(endpoint, wrap_error)? };
        let Some(is_local) = found else {
            return Ok(false);
        };
        endpoint.is_local = is_local;
        self.eps_resolved += 1;
        self.found_local |= is_local;
        Ok(true)
    }

// lookupIsLocal - resolves the endpoint host; None when it cannot be resolved yet.
    fn lookup_is_local(&self, endpoint: &Endpoint, wrap_error: fn(&Endpoint, Error) -> Error) -> Result<Option<bool>> {
        let hostname = endpoint.url.hostname();
        // Log the message to console about the host resolving
        let req_info = logger::ReqInfo::default();
        req_info.append_tags("host", &hostname);

        if self.srv.orchestrated && host_resolve_to_localhost(endpoint) {
            let err = anyhow!(
                "{} resolves to localhost in a containerized deployment, waiting for it to resolve to a valid IP",
                hostname
            );
            self.log_slow_resolve(req_info, &err, &hostname);
            return Ok(None);
        }

        // return err if not Docker or Kubernetes
        // We use IsDocker() to check for Docker environment
        // We use IsKubernetes() to check for Kubernetes environment
        match is_local_host(&hostname, &endpoint.url.port(), &self.srv.srv_port) {
            Ok(is_local) => Ok(Some(is_local)),
            Err(err) if !self.srv.orchestrated => Err(err),
            Err(err) => {
                self.log_slow_resolve(req_info, &wrap_error(endpoint, err), &hostname);
                Ok(None)
            }
        }
    }

// logSlowResolve - log error only if more than a second has elapsed
    fn log_slow_resolve(&self, req_info: logger::ReqInfo, err: &Error, hostname: &str) {
        let time_elapsed = Timestamp::now() - self.start_time;
        if time_elapsed > chrono::Duration::seconds(1) {
            let elapsed = units::duration_text(time_elapsed.to_std().unwrap_or_default(), "elapsed");
            req_info.append_tags("elapsedTime", &elapsed);
            let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info);
            boot_log_once_if(&ctx, Some(err), hostname, &[logger::ERROR_KIND]);
        }
    }
}
