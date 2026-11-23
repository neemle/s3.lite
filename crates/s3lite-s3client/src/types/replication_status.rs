use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

// ---------------------------------------------------------------------------------------------
// Replication status / retention / legal hold

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReplicationStatus(pub Cow<'static, str>);

impl Default for ReplicationStatus {
    fn default() -> Self {
        ReplicationStatus(Cow::Borrowed(""))
    }
}
