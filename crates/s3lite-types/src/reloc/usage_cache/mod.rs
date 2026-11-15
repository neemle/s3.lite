//! The scanner's data-usage cache (relocation step R12): `dataUsageCache` with its entries, tier statistics and
//! histograms, the msgp codecs of the cache file format and the pure helpers around them. The cache is stored in the
//! meta bucket and exchanged with peers during scans, so the encodings (cache versions 1..9, msgp keys) are contracts
//! pinned by `tests/golden_usage_cache.rs`.
//!
//! Persistence (`load` / `save` through `objectIO`) and the conversions that need object-layer types (`dui`,
//! `bucketsUsageInfo`, `tiersUsageInfo`) stay in the root crate, where they extend the types of this module through
//! extension traits with the same method names.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
// Names that the moved parts used to get from the `cmd` namespace, from the std prelude of the root crate or from
// sibling stems.
pub(crate) use crate::prelude::*;
pub(crate) use s3lite_bucket_rules::internal::bucket::replication;
pub(crate) use s3lite_gostd::vendor::context::Context;
pub(crate) use s3lite_gostd::vendor::msgp;
pub(crate) use s3lite_kernel::domain::kernel::global_context::GlobalContext;
pub(crate) use s3lite_madmin as madmin;
pub(crate) use s3lite_kernel::domain::kernel::units;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::collections::{HashMap, HashSet};
pub(crate) use std::sync::Arc;
pub(crate) use std::time::Duration;

// cmd::scannerLogIf: logs `err` under the "scanner" subsystem.
pub(crate) fn scannerLogIf(ctx: &Context, err: impl s3lite_logger::internal::logger::AsLogErr, errKind: &[&str]) {
    s3lite_logger::internal::logger::LogIf(ctx, "scanner", err, errKind);
}

// cmd::scannerLogOnceIf: logs `err` under the "scanner" subsystem once per `id`.
pub(crate) fn scannerLogOnceIf(ctx: &Context, err: impl s3lite_logger::internal::logger::AsLogErr, id: &str, errKind: &[&str]) {
    s3lite_logger::internal::logger::LogOnceIf(ctx, "scanner", err, id, errKind);
}

mod part_00_vocabulary;
mod part_01_data_usage_hash;
mod part_02_impl_data_usage_entry;
mod part_03_impl_size_histogram;
mod part_04_impl_data_usage_cache;
mod gen;
pub use part_00_vocabulary::*;
pub use part_01_data_usage_hash::*;
pub use part_02_impl_data_usage_entry::*;
pub use part_03_impl_size_histogram::*;
pub use part_04_impl_data_usage_cache::*;
