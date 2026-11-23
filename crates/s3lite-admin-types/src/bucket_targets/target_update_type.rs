use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};

// ---------------------------------------------------------------------------------------------
// Target update ops (the remote target edit)
// ---------------------------------------------------------------------------------------------

/// TargetUpdateType - type of update being performed on a remote target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetUpdateType(pub &'static str);

impl TargetUpdateType {
pub fn string(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for TargetUpdateType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
