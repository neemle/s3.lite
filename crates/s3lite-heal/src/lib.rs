//! s3lite-heal: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod admin_heal_ops;
pub use admin_heal_ops::*;
pub mod background_heal_ops;
pub use background_heal_ops::*;
pub mod background_newdisks_heal_ops;
pub use background_newdisks_heal_ops::*;
pub mod global_heal;
pub use global_heal::*;
pub mod healingmetric_string;
pub use healingmetric_string::*;
pub mod lowered;
pub use lowered::*;
pub mod mrf;
pub use mrf::*;
pub mod mrf_gen;
pub use mrf_gen::*;
#[cfg(test)]
mod mrf_tests;
