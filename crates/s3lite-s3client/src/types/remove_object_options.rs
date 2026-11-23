use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::advanced_remove_options::AdvancedRemoveOptions;

/// RemoveObjectOptions represents options specified by user for RemoveObject call
#[derive(Debug, Clone, Default)]
pub struct RemoveObjectOptions {
    pub force_delete: bool,
    pub version_id: String,
    pub internal: AdvancedRemoveOptions,
}
