use crate::prelude::*;
use crate::*;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_rebalance::rebalance_stats::RebalanceStats;
use crate::erasure_server_pool_rebalance::constants::{REBAL_META_FMT, REBAL_META_NAME, REBAL_META_VER};

// rebalanceMeta contains information pertaining to an ongoing rebalance operation.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalanceMeta")]
pub struct RebalanceMeta {
    #[serde(rename = "stopTs")]
    pub stopped_at: Timestamp, // Time when rebalance-stop was issued.
    #[serde(rename = "id")]
    pub id: String, // ID of the ongoing rebalance operation
    #[serde(rename = "pf")]
    pub percent_free_goal: f64, // Computed from total free space and capacity at the start of rebalance
    #[serde(rename = "rss")]
    pub pool_stats: Vec<Option<RebalanceStats>>, // Per-pool rebalance stats keyed by pool index
}

impl RebalanceMeta {
pub async fn load(&mut self, ctx: &Ctx, store: &dyn ObjectIO) -> Result<()> {
        self.load_with_opts(ctx, store, ObjectOptions::default()).await
    }

pub async fn load_with_opts(&mut self, ctx: &Ctx, store: &dyn ObjectIO, options: ObjectOptions) -> Result<()> {
        let (data, _) = read_config_with_metadata(ctx, store, REBAL_META_NAME, options).await?;

        // An empty file is read as a file that is not there, so what is read here is never empty.
        if data.len() <= 4 {
            return Err(anyhow!("rebalanceMeta: no data"));
        }

        // Read header
        match u16::from_le_bytes([data[0], data[1]]) {
            REBAL_META_FMT => {}
            _ => {
                return Err(anyhow!("rebalanceMeta: unknown format: {}", u16::from_le_bytes([data[0], data[1]])));
            }
        }
        match u16::from_le_bytes([data[2], data[3]]) {
            REBAL_META_VER => {}
            _ => {
                return Err(anyhow!("rebalanceMeta: unknown version: {}", u16::from_le_bytes([data[2], data[3]])));
            }
        }

        // OK, parse data.
        msgp::decode_guard("rebalanceMeta", || self.unmarshal_msg(&data[4..]).map(|_| ()))?;

        Ok(())
    }

pub async fn save_with_opts(&self, ctx: &Ctx, store: &dyn ObjectIO, options: ObjectOptions) -> Result<()> {
        let mut data: Vec<u8> = Vec::with_capacity(4);
        data.resize(4, 0);

        // Initialize the header.
        data[0..2].copy_from_slice(&REBAL_META_FMT.to_le_bytes());
        data[2..4].copy_from_slice(&REBAL_META_VER.to_le_bytes());

        let buffer = self.marshal_msg(data)?;

        save_config_with_opts(ctx, store, REBAL_META_NAME, &buffer, options).await
    }

pub async fn save(&self, ctx: &Ctx, store: &dyn ObjectIO) -> Result<()> {
        self.save_with_opts(ctx, store, ObjectOptions::default()).await
    }
}
