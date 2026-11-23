use crate::pkg::net as xnet;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use base64::Engine;
use chrono::DurationRound;
use sha1::Digest;
use tokio_util::sync::CancellationToken;
use crate::internal::{arn, config};
use crate::internal::config::endpoint::EndpointProbe;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
use crate::pkg::env;
use anyhow::anyhow;
use std::time::Duration;
use crate::internal::config::identity::plugin::config::auth_n_success_response::AuthNSuccessResponse;
use crate::internal::config::identity::plugin::config::auth_n_error_response::AuthNErrorResponse;

// AuthNResponse - represents a result of the authentication operation.
#[derive(Clone, Default)]
pub struct AuthNResponse {
    pub success: Option<AuthNSuccessResponse>,
    pub failure: Option<AuthNErrorResponse>,
}
