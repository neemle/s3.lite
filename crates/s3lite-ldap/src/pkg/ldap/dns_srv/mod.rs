//! `net.LookupSRV` (DOS-83: LDAP `srv_record_name`).
//!
//! A small DNS client over UDP (TCP when the answer is truncated) that follows the reference's pure resolver where it
//! is visible: resolv.conf (nameserver / search / domain / options ndots timeout attempts), `dnsConfig.nameList`
//! search order, RFC 2782 ordering (priority, then a weighted shuffle within a priority), the `DNSError` text (`lookup
//! <name> on <server>: <reason>`) and the target validation of `Resolver.LookupSRV`.

#![warn(unused_must_use)]

#[cfg(test)]
#[path = "dns_srv_tests.rs"]
mod tests;

#[cfg(test)]
mod dns_config_tests;

mod srv;
mod dns_error;
mod dns_conf;
mod lookup_srv;
mod name_domain;
mod reply;

pub use srv::SRV;
pub(crate) use dns_error::DNSError;
pub use dns_conf::DnsConf;
pub(crate) use lookup_srv::lookup_srv;
pub use lookup_srv::lookup_srv_with;

#[cfg(test)]
use name_domain::{domain_byte_ok, is_domain_name, read_name, shuffle_by_weight, sort_by_priority_weight};
#[cfg(test)]
use reply::Reply;
