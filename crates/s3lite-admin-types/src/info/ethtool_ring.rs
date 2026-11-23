use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;

#[repr(C)]
#[derive(Default)]
pub(crate) struct EthtoolRing {
    pub(super) cmd: u32,
    pub(super) rx_max_pending: u32,
    pub(super) rx_mini_max_pending: u32,
    pub(super) rx_jumbo_max_pending: u32,
    pub(super) tx_max_pending: u32,
    pub(super) rx_pending: u32,
    pub(super) rx_mini_pending: u32,
    pub(super) rx_jumbo_pending: u32,
    pub(super) tx_pending: u32,
}
