//! Items lowered out of `cmd/tier/part_02_impl_tier_config_mgr` so that the crates form a DAG (services split, phase A).

use crate::cmd::TierConfigMgr;

mod tier_config_mgr_impls;
mod tier_config_mgr_impls_2;
mod apply_credentials;
mod tier_slot;

pub use apply_credentials::{apply_azure_credentials, apply_new_credentials, apply_s3_credentials, new_tier_config_mgr};
pub use tier_slot::TierSlot;

s3lite_service_core::impl_hub_any!(TierConfigMgr);
