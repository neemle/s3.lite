//! The boot sequence of the server (`serverMain` of the Go port) as explicit stages. `build` runs S1-S14 (logger,
//! environment and command line, self tests, KMS, root credentials, service shells, grids, the HTTP listener) and
//! returns an [`AppRunner`]; `AppRunner::run` runs S15-S21 (object layer, quorum, config, IAM,
//! background services, the internal S3 client). The stage numbers are those
//! of the AppState design (spec node ad933013): the order is the Go order, it encodes real constraints (the HTTP listener
//! is up before the object layer exists; services are shells until `Init(objAPI)`).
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

use obj::{Obj};
use boot_init::{boot_configuration, check_tls_consistency, console_surface_for, first_failed_self_test, first_start_spec, in_order};
use config_init::{config_init_failure, init_server_config, new_http_server, new_object_layer, serve_http, set_node_names_hex, spawn_background_init, spawn_iam, until_read_healthy, verify_system_config, wait_for_quorum, warn_default_credentials};
use init_bucket::{init_batch_jobs, init_bucket_services, init_server_client, warn_standard_parity};
use stage::{Stage};
use object_boot::{ObjectBoot};
use constants::{DEFAULT_CONSOLE_DIR, FIRST_START_MESSAGE};
