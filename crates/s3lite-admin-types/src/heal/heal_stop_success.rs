use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::heal_start_success::HealStartSuccess;

// HealStopSuccess - holds information about a successfully stopped
// heal operation.
pub type HealStopSuccess = HealStartSuccess;
