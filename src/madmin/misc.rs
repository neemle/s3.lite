#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 misc items: admin API version, service actions, notification target status.
use crate::prelude::*;
use super::users::str_newtype;

/// AdminAPIVersion - admin api version used in the request.
pub const AdminAPIVersion: &str = "v3";
pub const AdminAPIVersionV2: &str = "v2";
pub const adminAPIPrefix: &str = "/minio/admin/v3";

// ---------------------------------------------------------------------------------------------
// Service actions (service-commands.go)
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// ServiceAction - type to restrict service-action values
    ServiceAction
);

/// ServiceActionRestart represents restart action
pub const ServiceActionRestart: ServiceAction = ServiceAction::from_static("restart");
/// ServiceActionStop represents stop action
pub const ServiceActionStop: ServiceAction = ServiceAction::from_static("stop");
/// ServiceActionFreeze represents freeze action
pub const ServiceActionFreeze: ServiceAction = ServiceAction::from_static("freeze");
/// ServiceActionUnfreeze represents unfreeze a previous freeze action
pub const ServiceActionUnfreeze: ServiceAction = ServiceAction::from_static("unfreeze");

// ---------------------------------------------------------------------------------------------
// Notification targets (info-commands.go)
// ---------------------------------------------------------------------------------------------

/// TargetIDStatus containsID and status
pub type TargetIDStatus = HashMap<String, super::Status>;
