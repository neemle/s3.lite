use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::client_options::ClientOptions;

/// Accepts both `Options{..}` and `&Options{..}` (Go passes `*Options`).
pub trait IntoOptions {
    fn into_options(self) -> ClientOptions;
}
