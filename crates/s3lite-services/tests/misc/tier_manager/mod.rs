//! The tier configuration manager: add, edit, remove and verify tiers against a remote S3, and the persisted tier-config.bin.

mod remote_tier;
mod configuration_object;

use remote_tier::{store_config_object};
