//! Items lowered out of `cmd/metacache_host` so that the crates form a DAG (services split, phase A).

use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_metacache::cmd::MetacacheManager;
use s3lite_ctx::Ctx;
use s3lite_metacache::{BucketListingMeta, DeleteAllSupport, MetacacheHost};

/// The host of the listing cache of the running server: reads the live state it was built over on every call.
pub struct RootMetacacheHost {
    pub app: &'static AppState,
}

impl RootMetacacheHost {
    /// The host over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { app }
    }
}

/// The listing cache manager of `app`, built over the host that reads that state on first use (the composition root
/// installs it while wiring; the object layer dependencies find it there).
pub fn metacache_of(app: &'static AppState) -> Arc<MetacacheManager> {
    let mut slot = app.infra.metacache.write();
    slot.get_or_insert_with(|| MetacacheManager::new(Arc::new(RootMetacacheHost::of(app)))).clone()
}
