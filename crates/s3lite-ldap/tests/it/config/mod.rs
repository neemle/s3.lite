//! `ldap::Config`: connecting (plain, ldaps, StartTLS, DNS SRV), the lookup bind, user and group lookups,
//! and every verdict of `Validate` / `ValidateOffline` / `ValidateLookup`, against the fake directory.

mod constants;
mod connect_srv;
mod lookup_username;
mod validate_user;
mod validate_lookup;

