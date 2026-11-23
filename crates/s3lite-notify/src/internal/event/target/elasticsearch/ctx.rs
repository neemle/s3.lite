use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::EventFormat;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use base64::Engine;
use highway::HighwayHash;
use std::collections::HashMap;
use crate::internal::event::target::json_bytes;

// xnet "pkg/net"




// TODO(port): elasticsearch7 (go-elasticsearch/v7) -> plain REST calls over `reqwest`.
// Go's context.Context (with 5s timeout) is represented by the request timeout `Duration`.
pub(crate) type Ctx = Duration;
