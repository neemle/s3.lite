//! PORT OF go-src/cmd/erasure-decode.go (363 lines)

#![warn(unused_must_use)]

mod reader_at_shared;
mod parallel_reader;
mod new_parallel_reader;
mod finished_read;
mod read_outcome;
mod read_future;
mod reads_in_flight;
mod read_round;
mod erasure_impls;
mod decode_range;
mod read_plan;
mod decode_request;

pub use reader_at_shared::ReaderAtShared;
pub(crate) use parallel_reader::ParallelReader;
pub(crate) use new_parallel_reader::new_parallel_reader;
pub use decode_range::DecodeRange;
pub use read_plan::ReadPlan;
pub use decode_request::DecodeRequest;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod short_read_tests;
#[cfg(test)]
mod pipeline_tests;

