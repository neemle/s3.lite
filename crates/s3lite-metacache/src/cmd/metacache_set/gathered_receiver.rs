use crate::cmd::metacache_set::gathered_results::GatheredResults;

pub(super) type GatheredReceiver = tokio::sync::oneshot::Receiver<GatheredResults>;
