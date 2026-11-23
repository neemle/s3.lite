#![warn(unused_must_use)]
//! madmin-go v3 misc items: admin API version, service actions, notification target status.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use super::users::str_newtype;


// ---------------------------------------------------------------------------------------------
// Service actions (service-commands.go)
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// ServiceAction - type to restrict service-action values
    ServiceAction
);

/// ServiceActionRestart represents restart action
pub const SERVICE_ACTION_RESTART: ServiceAction = ServiceAction::from_static("restart");
/// ServiceActionStop represents stop action
pub const SERVICE_ACTION_STOP: ServiceAction = ServiceAction::from_static("stop");
/// ServiceActionFreeze represents freeze action
pub const SERVICE_ACTION_FREEZE: ServiceAction = ServiceAction::from_static("freeze");
/// ServiceActionUnfreeze represents unfreeze a previous freeze action
pub const SERVICE_ACTION_UNFREEZE: ServiceAction = ServiceAction::from_static("unfreeze");

// ---------------------------------------------------------------------------------------------
// Notification targets (info-commands.go)
// ---------------------------------------------------------------------------------------------

/// TargetIDStatus containsID and status
pub type TargetIDStatus = HashMap<String, super::Status>;
