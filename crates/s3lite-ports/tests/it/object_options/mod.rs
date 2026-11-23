//! The option structs of the object layer and the helper logic they carry.

mod constants;
mod delete_version;
mod defaults_purge;

use constants::{ARN, VID};
use delete_version::{expiry_purge, reason};
