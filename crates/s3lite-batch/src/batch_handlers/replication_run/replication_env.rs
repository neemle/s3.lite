use crate::{BatchActor, ObjectLayer};
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;

/// What the copy of one object works with.
#[derive(Clone, Copy)]
pub struct ReplicationEnv<'a> {
    pub ctx: &'a Ctx,
    pub api: &'a dyn ObjectLayer,
    pub core: &'a s3c::Core,
    pub actor: BatchActor<'a>,
}
