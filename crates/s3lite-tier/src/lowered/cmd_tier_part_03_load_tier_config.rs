//! Items lowered out of `cmd/tier/part_03_load_tier_config` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::{HostPorts, ReplState};
use anyhow::Result;
use crate::cmd::TIER_CONFIG_FORMAT;
use crate::cmd::TIER_CONFIG_PATH;
use crate::cmd::TIER_CONFIG_V1;
use crate::cmd::TIER_CONFIG_VERSION;
use crate::cmd::TierConfigMgr;
use anyhow::anyhow;
use crate::cmd::new_tier_config_mgr;
use crate::cmd::read_config;
use s3lite_ctx::Ctx;

// loadTierConfig loads remote tier configuration from objAPI.
pub async fn load_tier_config(repl: &'static ReplState, host: HostPorts<'static>, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<TierConfigMgr> {
    // if objAPI == nil { return nil, PeerError::ServerNotInitialized } -- &dyn is never nil in Rust

    let data = read_config(ctx, &obj_api, &TIER_CONFIG_PATH).await?;

    if data.len() <= 4 {
        return Err(anyhow!("tierConfigInit: no data"));
    }

    // Read header
    let format = u16::from_le_bytes([data[0], data[1]]);
    match format {
        TIER_CONFIG_FORMAT => {}
        _ => return Err(anyhow!("tierConfigInit: unknown format: {format}")),
    }

    let config = new_tier_config_mgr(repl, host);
    let version = u16::from_le_bytes([data[2], data[3]]);
    match version {
        TIER_CONFIG_V1 | TIER_CONFIG_VERSION => {
            config.unmarshal_msg(&data[4..])?;
        }
        _ => return Err(anyhow!("tierConfigInit: unknown version: {version}")),
    }

    Ok(config)
}
