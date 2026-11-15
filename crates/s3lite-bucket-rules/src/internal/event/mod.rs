//! Go package `internal/event`, the rules half: names, ARNs, target IDs, rules, rule maps and the bucket
//! notification configuration. The targets and the target list live in the notify layer (root crate for now).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod arn;
pub use arn::*;
mod config;
pub use config::*;
mod errors;
pub use errors::*;
mod event;
pub use event::*;
mod name;
pub use name::*;
mod rules;
pub use rules::*;
mod rulesmap;
pub use rulesmap::*;
mod targetid;
pub use targetid::*;
mod targetidset;
pub use targetidset::*;
mod targetlookup;
pub use targetlookup::*;
