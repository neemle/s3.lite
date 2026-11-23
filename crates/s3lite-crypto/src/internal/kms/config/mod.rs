//! PORT OF go-src/internal/kms/config.go (441 lines)

#![warn(unused_must_use)]

pub mod tls;
mod key_kes;
mod kes_complete;
mod constants;
mod connection_options;

pub use key_kes::{open_connection, replicate_key_id};
pub use kes_complete::{expand_endpoints, is_present};
pub(crate) use constants::{
    ENV_KESAPI_KEY, ENV_KES_CLIENT_CERT, ENV_KES_CLIENT_KEY, ENV_KES_CLIENT_PASSWORD,
    ENV_KES_DEFAULT_KEY, ENV_KES_ENDPOINT, ENV_KES_SERVER_CA, ENV_KMSAPI_KEY, ENV_KMS_DEFAULT_KEY,
    ENV_KMS_ENCLAVE, ENV_KMS_ENDPOINT, ENV_KMS_SECRET_KEY_FILE,
};
pub use constants::{ENV_KMS_REPLICATE_KEY_ID, ENV_KMS_SECRET_KEY};
pub use connection_options::ConnectionOptions;

use key_kes::{any_env_present, check_static_key_complete, drop_implicit_static_key_env, refuse_min_kms, require_env};
use constants::{REPLICATE_KEY_ID};
