use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;

// HandlerID is the ID for the handler of a specific type.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash, Serialize, Deserialize)]
pub struct HandlerID(pub u8);
