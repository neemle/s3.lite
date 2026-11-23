//! The owner cells of the node: the process facts (`RuntimeState`) and the reloadable configuration (`ConfigState`). They are not
//! slices of the process state any more (DOS-106): the composition root builds them, writes them at boot, and the config
//! applier writes the settings; everything else reads through the narrow ports of [`HostPorts`](crate::cmd::HostPorts).
#![warn(unused_must_use)]
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

/// Process facts and reloadable configuration of one node (one per process, one per test bed).
pub struct HostCells {
    pub rt: RuntimeState,
    pub cfg: ConfigState,
}

impl HostCells {
    pub const fn new() -> Self {
        Self { rt: RuntimeState::new(), cfg: ConfigState::new() }
    }

    /// Cells that live as long as the process (a test bed leaks one per state).
    pub fn leaked() -> &'static HostCells {
        Box::leak(Box::new(Self::new()))
    }
}

impl Default for HostCells {
    fn default() -> Self {
        Self::new()
    }
}
