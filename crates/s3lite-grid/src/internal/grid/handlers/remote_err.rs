use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::types::{MSS, NoPayload, Recycler, URLValues};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::connection::grid_log_once_if;
use crate::internal::grid::grid::ERR_DISCONNECTED;
use crate::internal::grid::manager::Manager;
use crate::internal::grid::trace::TraceParam;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::Bytes;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::bpool;
use std::any::Any;
use crate::internal::grid::stream::Stream;
use crate::internal::grid::handlers::remote_err_2::is_remote_err;

// RemoteErr is a remote error type.
// Any error seen on a remote will be returned like this.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RemoteErr(pub String);

impl From<&str> for RemoteErr {
    fn from(text: &str) -> Self {
        RemoteErr(text.to_string())
    }
}

impl From<String> for RemoteErr {
    fn from(text: String) -> Self {
        RemoteErr(text)
    }
}

impl RemoteErr {
pub fn error(&self) -> String {
        self.0.clone()
    }

// Is returns if the string representation matches.
    // (Go: r == nil || other == nil => r == other; else errors.As(other,&o) => r == &o which compares
    // pointers and is therefore always false.)
    pub fn is(remote_error: Option<&RemoteErr>, other: Option<&Error>) -> bool {
        if remote_error.is_none() || other.is_none() {
            return remote_error.is_none() && other.is_none();
        }
        let other = other.unwrap();
        if is_remote_err(other).is_some() {
            return false;
        }
        false
    }
}

impl std::fmt::Display for RemoteErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RemoteErr {}
