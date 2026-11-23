//! PORT OF go-src/cmd/bucket-policy.go (452 lines)

#![warn(unused_must_use)]

mod policy_sys;

pub use policy_sys::{get_sts_condition_values, new_policy_sys_over};
