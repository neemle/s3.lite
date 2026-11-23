use crate::info::ethtool::Ethtool;
use crate::info::ethtool_channels::EthtoolChannels;
use crate::info::ethtool_drvinfo::EthtoolDrvinfo;
use crate::info::ethtool_ring::EthtoolRing;
use crate::info::sysroot::{Fixture, block_on};
use std::collections::HashMap;

pub(super) struct FakeEthtool {
    pub(super) ring: bool,
    pub(super) channels: bool,
    pub(super) drv: bool,
}

impl Ethtool for FakeEthtool {
    fn drvinfo(&self, _: &str) -> Res<EthtoolDrvinfo> {
        if !self.drv {
            return Err("operation not supported".into());
        }
        let mut di: EthtoolDrvinfo = unsafe { std::mem::zeroed() };
        di.driver[..3].copy_from_slice(b"e1k");
        di.fw_version[..2].copy_from_slice(b"v2");
        Ok(di)
    }

    fn ring(&self, _: &str) -> Res<EthtoolRing> {
        if !self.ring {
            return Err("no ring".into());
        }
        Ok(EthtoolRing { rx_max_pending: 4096, tx_max_pending: 2048, rx_pending: 512, tx_pending: 256, ..Default::default() })
    }

    fn channels(&self, _: &str) -> Res<EthtoolChannels> {
        if !self.channels {
            return Err("no channels".into());
        }
        Ok(EthtoolChannels { max_combined: 8, combined_count: 4, ..Default::default() })
    }
}
