use crate::*;
use crate::prelude::*;
use crate::s3_client::pkg::tags;

/// taggingProxyTarget keeps the exact client and tags that were authorized.
/// A second discovery must not introduce an unauthorized destination.
#[derive(Clone)]
pub struct TaggingProxyTarget {
    pub client: Arc<TargetClient>,
    pub tags: Option<tags::Tags>,
}
