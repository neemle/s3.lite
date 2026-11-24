//! PORT OF go-src/internal/kms/config.go (441 lines)

#![warn(unused_must_use)]

pub mod tls;
mod key_kes;
mod kes_complete;
mod constants;
mod connection_options;

pub use key_kes::{open_connection, replicate_key_id};
pub use kes_complete::{expand_endpoints, is_present};
pub use constants::{ENV_KMS_REPLICATE_KEY_ID, ENV_KMS_SECRET_KEY};
pub use connection_options::ConnectionOptions;


#[cfg(test)]
mod constants_tests;
