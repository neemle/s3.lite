//! The boot sequence of the server (`serverMain` of the reference port) as explicit stages. `build` runs S1-S14 (logger,
//! environment and command line, self tests, KMS, root credentials, service shells, grids, the HTTP listener) and returns an
//! [`AppRunner`]; `AppRunner::run` runs S15-S21 (object layer, quorum, config, IAM, background services, the internal S3
//! client). The stage numbers are those of the AppState design (spec node ad933013): the order is the reference order, it
//! encodes real constraints (the HTTP listener is up before the object layer exists; services are shells until
//! `Init(objAPI)`).
//!
//! Every stage takes the process state explicitly ([`App`]); nothing below `main` reaches for a process-wide accessor. A stage
//! that cannot go on returns a [`BootError`]; the stages never end the process.

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod obj;
mod boot_warnings;
mod app_runner;
mod boot_init;
mod config_init;
mod init_bucket;
mod stage;
mod object_boot;
mod constants;

pub(crate) use boot_warnings::BootWarnings;
pub(crate) use app_runner::AppRunner;
pub(crate) use boot_init::{build, wired};

#[cfg(test)]
use boot_init::{boot_configuration, check_tls_consistency, console_surface_for, first_failed_self_test, first_start_spec, in_order, init_root_credentials};
#[cfg(test)]
use object_boot::ObjectBoot;
