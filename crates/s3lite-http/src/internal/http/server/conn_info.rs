use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_tlskit::TlsConnInfo;
use crate::internal::http::server::upgrade::UpgradeSlot;
use crate::internal::http::server::serve_cfg::ServeCfg;
use crate::internal::http::server::active_tracker::ActiveTracker;

pub(super) struct ConnInfo {
    pub(super) serve: Arc<ServeCfg>,
    pub(super) remote: String,
    pub(super) tls: Option<TlsConnInfo>,
    pub(super) ctx: Ctx,
    pub(super) tracker: Arc<ActiveTracker>,
    // receives the connection when a handler switched protocols, see ConnMeta::take_upgrade
    pub(super) upgrade: UpgradeSlot,
    pub(super) h2: bool,
}
