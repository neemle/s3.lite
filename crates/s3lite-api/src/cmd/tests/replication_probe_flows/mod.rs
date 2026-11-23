//! The replication calls of a bucket that need a target that answers or fails in a chosen way: the check of the credentials against
//! an S3 target that is no s3.lite (it accepts the probe objects), against targets that deny one step of the probe, a target of a
//! rule that is not registered or has no object lock, a target on this very server; the reset when its target went away or the
//! store fails; the reset status when the store fails; the bandwidth in the metrics.

mod constants;
mod target_that;
mod replicate_object;
mod scripted_target;
mod unencodable;

use constants::{ACCESS_DENIED, VERSIONING_ENABLED};
use target_that::{metrics_when, replicating_pair};
use scripted_target::{ScriptedTarget};
use unencodable::{Unencodable};
