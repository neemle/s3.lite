use futures::stream::FuturesUnordered;
use crate::cmd::erasure_decode::read_future::ReadFuture;

pub(super) type ReadsInFlight = FuturesUnordered<ReadFuture>;
