use std::sync::Arc;
use crate::cmd::metacache_stream::MetacacheWriterInner;

pub(super) type SharedWriterInner = Arc<tokio::sync::Mutex<MetacacheWriterInner>>;
