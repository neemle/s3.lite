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
use crate::info::sys_info::ethtool_ioctl;
use crate::info::constants::{ETHTOOL_GCHANNELS, ETHTOOL_GDRVINFO, ETHTOOL_GRINGPARAM};
use crate::info::res::Res;
use crate::info::ethtool_drvinfo::EthtoolDrvinfo;
use crate::info::ethtool_ring::EthtoolRing;
use crate::info::ethtool_channels::EthtoolChannels;
use crate::info::ethtool::Ethtool;

/// An AF_INET datagram socket the ethtool ioctls are issued on.
pub(crate) struct IoctlSocket(pub(super) i32);

impl Ethtool for IoctlSocket {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo> {
        let mut di: EthtoolDrvinfo = unsafe { std::mem::zeroed() };
        di.cmd = ETHTOOL_GDRVINFO;
        ethtool_ioctl(self.0, iface, &mut di)?;
        Ok(di)
    }

    fn ring(&self, iface: &str) -> Res<EthtoolRing> {
        let mut ring = EthtoolRing { cmd: ETHTOOL_GRINGPARAM, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ring).and(Ok(ring))
    }

    fn channels(&self, iface: &str) -> Res<EthtoolChannels> {
        let mut ch = EthtoolChannels { cmd: ETHTOOL_GCHANNELS, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ch).and(Ok(ch))
    }
}
