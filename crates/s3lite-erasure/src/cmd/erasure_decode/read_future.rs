use crate::cmd::erasure_decode::finished_read::FinishedRead;

pub(super) type ReadFuture = std::pin::Pin<Box<dyn std::future::Future<Output = FinishedRead> + Send>>;
