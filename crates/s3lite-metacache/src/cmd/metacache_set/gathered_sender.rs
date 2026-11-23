use crate::cmd::metacache_set::gathered_results::GatheredResults;

pub(super) type GatheredSender = tokio::sync::oneshot::Sender<GatheredResults>;
