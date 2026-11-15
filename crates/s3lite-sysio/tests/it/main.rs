//! Integration tests of s3lite-sysio: only the public contract (`s3lite_sysio::{disk, lock, mountinfo, sys}`).
#[cfg(target_os = "linux")]
mod contract;
mod fsmode;
mod fsops;
mod sys_diff;
