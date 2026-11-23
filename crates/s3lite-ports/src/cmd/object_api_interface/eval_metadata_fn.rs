use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::ReplicateDecision;
use crate::prelude::Error;
use std::sync::Arc;
use futures::future::BoxFuture;

// EvalMetadataFn validates input objInfo and GetObjectInfo error and returns an updated metadata and replication decision if any.
// It is async (replication / retention evaluation awaits); the ObjectInfo is passed by value and handed back updated.
pub type EvalMetadataFn = Arc<dyn Fn(ObjectInfo, Option<Error>) -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> + Send + Sync>;
