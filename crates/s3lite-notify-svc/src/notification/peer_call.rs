use crate::prelude::Result;
use std::sync::Arc;
use crate::{NotificationPeerErr, context_canceled, peers_log_once_if};
use crate::pkg::net as xnet;
use futures::future::BoxFuture;
use rand::{RngExt, SeedableRng};
use crate::pkg::workers;
use s3lite_ctx::Ctx;
use std::time::Duration;
use crate::notification::peer_notification::peer_log_ctx;

/// One call to a peer, run on its own task: retried while it fails, its last error kept for the peer.
pub(super) struct PeerCall {
    pub(super) workers: Arc<workers::Workers>,
    pub(super) errs: Arc<parking_lot::Mutex<Vec<NotificationPeerErr>>>,
    pub(super) attempts: i32,
    pub(super) ctx: Ctx,
    pub(super) index: usize,
    pub(super) address: xnet::Host,
}

impl PeerCall {
/// Not generic over the call (one instance of this loop, whatever the fan-out that makes the call).
    pub(super) async fn run(&self, call: &(dyn Fn() -> BoxFuture<'static, Result<()>> + Send + Sync)) {
        let mut random = rand::rngs::StdRng::from_rng(&mut rand::rng());
        // defer g.workers.Give()
        self.errs.lock()[self.index] = NotificationPeerErr { host: self.address.clone(), err: None };

        for attempt in 0..self.attempts {
            self.errs.lock()[self.index].err = None;
            let Err(error) = call().await else { break };
            // A canceled context is not retried.
            let canceled = context_canceled(&self.ctx);
            let exhausted = attempt + 1 >= self.attempts;
            // The error of the last attempt is logged.
            if exhausted && !canceled {
                peers_log_once_if(&peer_log_ctx(&self.ctx, "peerAddress", &self.address.string()), Some(&error), &self.address.string(), &[]);
            }
            self.errs.lock()[self.index].err = Some(error);
            if exhausted || canceled {
                break;
            }

            // Wait for a minimum of 100ms and dynamically increase this based on number of attempts.
            tokio::time::sleep(Duration::from_millis(100) + Duration::from_secs_f64(random.random::<f64>())).await;
        }
        self.workers.give();
    }
}
