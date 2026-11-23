use crate::chain::CloseGuard;
use s3lite_services::internal::hash;
use s3lite_types::reloc::readers::PutObjReader;
use std::sync::Arc;

/// The streams of the stored object: what the object layer reads, and what it reports back to the client.
pub(crate) struct Pipeline {
    pub hash: Arc<hash::Reader>,
    pub preader: PutObjReader,
    pub size: i64,
    pub actual: i64,
    pub _guard: CloseGuard,
}
