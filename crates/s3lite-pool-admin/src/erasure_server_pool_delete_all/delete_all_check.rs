use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

// DeleteAllCheck says what deleteAllDrives checks on the drives of a set.
#[derive(Clone, Copy)]
pub struct DeleteAllCheck<'a> {
    pub ctx: &'a Ctx,
    pub object: ObjectRef<'a>,
    // The version IDs the purge approved.
    pub ids: &'a HashSet<String>,
    pub lock_enabled: bool,
}
