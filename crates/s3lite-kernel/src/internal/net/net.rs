//! PORT OF go-src/internal/net/net.go (41 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::net::netdev::NetDevLine;
use crate::prelude::Result;
use base64::Engine as _;

// GetInterfaceNetStats - get procfs.NetDevLine by interfaceName
// (admin_types::NetDevLine mirrors procfs.NetDevLine)
pub fn get_interface_net_stats(interf: &str) -> Result<NetDevLine> {
    net_stats_of(procfs::process::Process::myself().and_then(|process| process.dev_status()), interf)
}

// netStatsOf picks one interface out of the (possibly failed) procfs read.
pub(crate) fn net_stats_of(dev: procfs::ProcResult<std::collections::HashMap<String, procfs::net::DeviceStatus>>, interf: &str) -> Result<NetDevLine> {
    let net_dev = dev.map_err(anyhow::Error::new)?;
    let Some(ndl) = net_dev.get(interf) else {
        return Err(anyhow!("{} interface not found", interf));
    };
    Ok(ndl.clone().into())
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
