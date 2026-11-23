//! PORT OF go-src/cmd/admin-handlers-idp-ldap.go (659 lines)

#![warn(unused_must_use)]

mod admin_api_handlers;
mod failable;
mod service_key;

pub use service_key::ldap_list_kinds;

use failable::{Failable};
use service_key::{service_key_info};
