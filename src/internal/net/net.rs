//! PORT OF go-src/internal/net/net.go (41 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// GetInterfaceNetStats - get procfs.NetDevLine by interfaceName
// (madmin::NetDevLine mirrors procfs.NetDevLine; procfs itself is linux-only)
#[cfg(target_os = "linux")]
pub fn GetInterfaceNetStats(interf: &str) -> Result<crate::madmin::NetDevLine> {
    let proc = procfs::process::Process::myself().map_err(anyhow::Error::new)?;
    let netDev = proc.dev_status().map_err(anyhow::Error::new)?;
    let ndl = match netDev.get(interf) {
        Some(ndl) => ndl,
        None => return Err(anyhow!("{} interface not found", interf)),
    };
    Ok(ndl.clone().into())
}

#[cfg(not(target_os = "linux"))]
pub fn GetInterfaceNetStats(interf: &str) -> Result<crate::madmin::NetDevLine> {
    Err(anyhow!("{} interface stats not supported on this platform", interf))
}
