use crate::common::*;
use s3lite_metacache::cmd::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use s3lite_metacache::MetacacheHost;
use tokio::sync::mpsc::{Receiver, Sender, channel};

pub(super) type Answer = Box<dyn FnMut(Vec<MetaCacheEntry>) -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> + Send>;
