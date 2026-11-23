use tokio_util::sync::CancellationToken;

// ---- deadlines ----

// The tests run `WithDeadline` through one closure/future type, so every branch of the generic function is covered by a
// single instantiation.
pub(super) type WorkFn = Box<dyn FnOnce(CancellationToken) -> futures::future::BoxFuture<'static, anyhow::Result<u8>> + Send>;
