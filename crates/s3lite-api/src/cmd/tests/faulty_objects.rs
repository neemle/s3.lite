//! The faulty object layer of the testkit, and the sweeps that report what the admin API answered to each failing storage call.
use crate::cmd::tests::server::Reply;
pub(crate) use s3lite_testkit::faulty_objects::FaultyObjects;

/// `sweep` and `sweep_after` of the faulty layer with the HTTP status of each reply as the outcome.
pub(crate) trait StatusSweeps {
    /// Runs the call once for each storage call it makes, with that storage call failing, and gives the status of each reply: every
    /// error branch behind a storage call of the handler is taken once.
    async fn sweep<F, Fut>(&self, call: F) -> Vec<u16>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>;

    /// The same, with something to set up before each run of the call (its storage calls do not fail).
    async fn sweep_after<S, SetUp, F, Fut>(&self, set_up: S, call: F) -> Vec<u16>
    where
        S: FnMut() -> SetUp,
        SetUp: std::future::Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>;
}

impl StatusSweeps for FaultyObjects {
    async fn sweep<F, Fut>(&self, call: F) -> Vec<u16>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        self.sweep_in_call_after(|| async {}, call).await.into_iter().map(|reply| reply.status).collect()
    }

    async fn sweep_after<S, SetUp, F, Fut>(&self, set_up: S, call: F) -> Vec<u16>
    where
        S: FnMut() -> SetUp,
        SetUp: std::future::Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        self.sweep_in_call_after(set_up, call).await.into_iter().map(|reply| reply.status).collect()
    }
}
