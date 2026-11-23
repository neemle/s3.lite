//! PORT OF go-src/cmd/bootstrap-peer-server.go (288 lines)

#![warn(unused_must_use)]

mod bootstrap_rest_server;
mod server_system_config;
mod binary_checksum;
mod constants;
mod bootstrap_rest_client;
mod verification_findings;
mod peer_verification;

pub(crate) use bootstrap_rest_server::BootstrapRESTServer;
pub use server_system_config::ServerSystemConfig;
pub use binary_checksum::{declared_binary_checksum, get_server_system_cfg, verify_server_system_config};
pub(crate) use binary_checksum::{
    binary_checksum_of, declared_checksum_of, get_binary_checksum, new_bootstrap_rest_clients,
    register_bootstrap_rest_handlers, waiting_messages,
};
pub use constants::{BOOTSTRAP_GO_CHECKSUM_ENV, SKIP_ENVS};
pub(crate) use constants::{BINARY_CHECKSUM, SERVER_VERIFY_HANDLER};
pub(crate) use bootstrap_rest_client::BootstrapRESTClient;
pub(crate) use verification_findings::VerificationFindings;

use binary_checksum::{fmt_slice};
use peer_verification::{PeerVerification};
