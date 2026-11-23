use s3lite_metacache::cmd::*;
use futures::future::BoxFuture;

pub(super) type Answer = Box<dyn FnMut(Vec<MetaCacheEntry>) -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> + Send>;
