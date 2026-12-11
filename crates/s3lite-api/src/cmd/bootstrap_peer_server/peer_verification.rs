use crate::cmd::*;
use crate::prelude::*;
use rand::RngExt;
use s3lite_ctx::Ctx;
use crate::internal::{grid, logger};
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::binary_checksum::{get_server_system_cfg, new_bootstrap_rest_clients, waiting_messages};
use crate::cmd::bootstrap_peer_server::BootstrapRESTClient;
use crate::cmd::bootstrap_peer_server::VerificationFindings;
use crate::cmd::bootstrap_peer_server::server_system_config::DiskSettingMismatch;

/// The check of the server configuration against the peers at start-up: it asks them in rounds until at least half of
/// them are online with a configuration that matches.
pub(super) struct PeerVerification<'a> {
    pub(super) app: &'a AppState,
    pub(super) ctx: &'a Ctx,
    pub(super) config: ServerSystemConfig,
    pub(super) clients: Vec<BootstrapRESTClient>,
    // the findings are shared by the concurrent checks of a round
    pub(super) findings: parking_lot::Mutex<VerificationFindings>,
    // the first peer whose settings of the disk format differ from ours: the verification does not go on past it
    pub(super) refusal: parking_lot::Mutex<Option<anyhow::Error>>,
}

impl<'a> PeerVerification<'a> {
/// After this many rounds without success the waiting is logged.
    const ROUNDS_BEFORE_LOGGING: i32 = 20;

pub(super) fn new(app: &'a AppState, ctx: &'a Ctx, endpoint_server_pools: &EndpointServerPools, gm: &grid::Manager) -> Self {
        let host = app.host_ports();
        PeerVerification {
            app,
            ctx,
            config: get_server_system_cfg(endpoint_server_pools, &host.node.sys_dirs(), host.node.meta_prefix(), s3lite_kernel::domain::kernel::vendor::active()),
            clients: new_bootstrap_rest_clients(endpoint_server_pools, gm),
            findings: parking_lot::Mutex::new(VerificationFindings { online_servers: 0, offline_endpoints: Vec::new(), incorrect_configs: Vec::new() }),
            refusal: parking_lot::Mutex::new(None),
        }
    }

pub(super) async fn run(&self) -> Result<()> {
        let mut rounds: i32 = 0;
        while self.findings.lock().online_servers < self.clients.len() / 2 {
            self.findings.lock().online_servers = 0;
            futures::future::join_all(self.clients.iter().map(|client| self.check(client))).await;
            // a peer with another disk format is no peer to wait for, nor one to ignore because enough others match
            if let Some(error) = self.refusal.lock().take() {
                return Err(error);
            }
            // select { case <-ctx.Done(): return ctx.Err() default: ... }
            if let Some(error) = self.ctx.err() {
                return Err(error.into());
            }
            // Sleep and stagger to avoid blocked CPU and thundering
            // herd upon start up sequence.
            let jitter = Duration::from_nanos(rand::rng().random_range(0..Duration::from_millis(100).as_nanos() as u64));
            tokio::time::sleep(Duration::from_millis(25) + jitter).await;
            rounds += 1;
            let mut findings = self.findings.lock();
            // after 20 rounds start logging that servers are not reachable yet
            if rounds >= Self::ROUNDS_BEFORE_LOGGING {
                self.log_waiting(&findings);
                rounds = 0; // reset to log again after 20 rounds.
            }
            findings.offline_endpoints = Vec::new();
            findings.incorrect_configs = Vec::new();
        }
        Ok(())
    }

fn log_waiting(&self, findings: &VerificationFindings) {
        for message in waiting_messages(self.clients.len() / 2, findings) {
            logger::info(&message, &[]);
        }
    }

/// Verifies the configuration of one peer and notes what came out.
    async fn check(&self, client: &BootstrapRESTClient) {
        let ctx = self.ctx.with_timeout(Duration::from_secs(2));
        let verified = client.verify(self.app, &ctx, &self.config).await;
        ctx.cancel();
        self.note(&client.to_string(), verified);
    }

/// Notes what the verification of the peer `peer` came out with.
    pub(super) fn note(&self, peer: &str, verified: Result<()>) {
        let mut findings = self.findings.lock();
        match verified {
            Err(error) => {
                bootstrap_trace_msg(self.app, &format!("bootstrapVerify: {}, endpoint: {}", error, peer));
                if is_network_error(Some(&error)) {
                    findings.offline_endpoints.push(anyhow!("{} is unreachable: {}", peer, error));
                } else if error.downcast_ref::<DiskSettingMismatch>().is_some() {
                    let mut refusal = self.refusal.lock();
                    refusal.get_or_insert_with(|| anyhow!("{peer} has other disk settings: {error}"));
                } else {
                    boot_log_once_if(&Ctx::background(), &anyhow!("{} has incorrect configuration: {}", peer, error), &format!("incorrect_{}", peer), &[]);
                    findings.incorrect_configs.push(anyhow!("{} has incorrect configuration: {}", peer, error));
                }
            }
            Ok(()) => findings.online_servers += 1,
        }
    }
}

#[cfg(test)]
mod tests;
