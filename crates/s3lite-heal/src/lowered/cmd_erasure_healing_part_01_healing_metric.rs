//! Items lowered out of `cmd/erasure_healing/part_01_healing_metric` so that the crates form a DAG (services split, phase A).

use s3lite_admin_types;
use s3lite_ctx::Ctx;
use crate::internal::logger;
pub use s3lite_types::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};

pub type HealingMetric = u8;
