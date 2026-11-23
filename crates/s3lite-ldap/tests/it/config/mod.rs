//! `ldap::Config`: connecting (plain, ldaps, StartTLS, DNS SRV), the lookup bind, user and group lookups,
//! and every verdict of `Validate` / `ValidateOffline` / `ValidateLookup`, against the fake directory.

mod constants;
mod connect_srv;
mod lookup_username;
mod validate_user;
mod validate_lookup;

use constants::{GROUP_FILTER};
use connect_srv::{cfg, closed_addr, expect_ok, srv_cfg, verdict, with_resolver};
