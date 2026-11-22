//! Items lowered out of `cmd/data_scanner/part_04_scanner_item` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::color;

pub static APPLY_ACTIONS_LOG_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| color::green("applyActions:"));
