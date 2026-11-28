use crate::prelude::*;
use crate::admin_types;
use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::bucket_targets::url_health::probe;
use crate::bucket_targets::target_health::TargetHealth;

/// The client of the probes: no credentials, the default transport.
#[derive(Clone)]
pub struct HealthClient {
    pub(super) http: Arc<dyn RoundTripper>,
}

impl HealthClient {
    pub fn new() -> Result<HealthClient> {
        Ok(HealthClient { http: Arc::new(reqwest::Client::builder().build()?) })
    }

    /// Probes the liveness endpoint of every server concurrently; the outcomes arrive on the channel as they are known.
    pub fn alive(&self, ctx: &CancellationToken, servers: Vec<admin_types::ServerProperties>) -> mpsc::Receiver<TargetHealth> {
        let (sender, receiver) = mpsc::channel(servers.len().max(1));
        for server in servers {
            let (sender, http, ctx) = (sender.clone(), self.http.clone(), ctx.clone());
            tokio::spawn(async move {
                let _ = sender.send(probe(http.as_ref(), &ctx, &server).await).await;
            });
        }
        receiver
    }
}
