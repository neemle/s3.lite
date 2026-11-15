//! PORT OF go-src/cmd/data-usage-cache.go (1324 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
// The cache types, codecs and pure helpers moved to s3lite-types (reloc::usage_cache); the persistence part stays here.
mod part_03_impl_size_histogram;
pub use part_03_impl_size_histogram::*;
