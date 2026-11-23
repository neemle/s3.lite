use crate::tests::{FaultyObjects, Gateway, Reply, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;
use std::sync::Arc;
use crate::tests::faults::bucket_failing::{assert_complete, prepare};
use crate::tests::faults::start::Start;

/// A server whose object layer fails where it is told to.
pub(super) struct Site {
    pub(super) gateway: &'static Gateway,
    pub(super) faulty: Arc<FaultyObjects>,
    /// The metadata of the bucket is dropped from the memory of the server before the request, so that the request reads it from the
    /// drives (through the failing layer) as the first request after a restart does.
    pub(super) cold: std::cell::Cell<bool>,
}

impl Site {
/// Runs the request of `build` once per storage call it makes (a fresh bucket each time, in the state `start` gives it) with that
    /// call failing, and gives the replies.
    pub(super) async fn sweep(&self, what: &str, start: Start, build: impl Fn(&str) -> Req) -> Vec<Reply> {
        self.sweep_with(what, start, |_, _| Box::pin(async {}), build).await
    }

/// The same, with more to set up after the bucket is made.
    pub(super) async fn sweep_with(
        &self,
        what: &str,
        start: Start,
        more: impl Fn(&'static Gateway, String) -> BoxFuture<'static, ()>,
        build: impl Fn(&str) -> Req,
    ) -> Vec<Reply> {
        let gateway: &'static Gateway = self.gateway;
        let cold = self.cold.get();
        let current = parking_lot::Mutex::new(String::new());
        let replies = self
            .faulty
            .sweep(
                || {
                    let name = gateway.bucket_name("fault");
                    *current.lock() = name.clone();
                    let more = &more;
                    async move {
                        prepare(gateway, &name, start).await;
                        more(gateway, name.clone()).await;
                        if cold {
                            let metadata = gateway.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
                            metadata.remove_entries(&[name]);
                        }
                    }
                },
                || {
                    let request = build(&current.lock());
                    request.send(gateway)
                },
            )
            .await;
        assert_complete(&replies, what);
        replies
    }
}
