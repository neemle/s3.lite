
// ---- errgroup ----

// Tasks are passed as boxed trait objects so that each `GroupTask` impl and `Group::the reference` is exercised
// through a single instantiation covering all of its branches.
pub(super) type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;
