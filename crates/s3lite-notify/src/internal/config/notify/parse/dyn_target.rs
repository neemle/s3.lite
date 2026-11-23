use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use crate::internal::{config, event, logger};
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::pkg::env;

pub(super) type DynTarget = Arc<dyn event::Target>;
