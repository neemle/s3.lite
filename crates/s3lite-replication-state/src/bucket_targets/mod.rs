//! PORT OF go-src/cmd/bucket-targets.go (768 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod constants;
mod url_health;
mod arn_target;
mod arn_errs;
mod bucket_target_sys;
mod bucket_target_sys_check_list;
mod bucket_target_sys_mark_get;
mod bucket_target_sys_get_update;
#[cfg(test)]
pub(crate) use bucket_target_sys_get_update::REPLICATION_APP_NAME;
mod target_health;
mod health_client;
#[cfg(test)]
mod health_client_tests;
#[cfg(test)]
mod target_admin_tests;
#[cfg(test)]
mod target_metadata_tests;
#[cfg(test)]
mod destination_tests;
#[cfg(test)]
mod target_probe_tests;

pub use constants::{DEFAULT_HEALTH_CHECK_DURATION, DEFAULT_HEALTH_CHECK_RELOAD_DURATION};
pub use url_health::{generate_arn, new_bucket_target_sys, url_host};
pub use arn_target::ArnTarget;
pub use arn_errs::ArnErrs;
pub use bucket_target_sys::BucketTargetSys;
pub use target_health::TargetHealth;
pub use health_client::HealthClient;

