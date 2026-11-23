//! PORT OF go-src/cmd/admin-handlers-idp-config.go (439 lines)

#![warn(unused_must_use)]

mod failable;
mod idp_kind;
mod idp_config;
mod admin_api_handlers;

pub use idp_kind::IdpKind;
pub use idp_config::{handle_create_update_validation, idp_config_line, idp_config_type};

use failable::{Failable};
use idp_config::{idp_target};
