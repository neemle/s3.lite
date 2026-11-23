//! PORT OF go-src/cmd/erasure-decode.go (363 lines)

#![warn(unused_must_use)]

mod reader_at_shared;
mod parallel_reader;
mod parallel_reader_2;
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
pub(crate) use parallel_reader_2::new_parallel_reader;
pub use decode_range::DecodeRange;
pub use read_plan::ReadPlan;
pub use decode_request::DecodeRequest;

use finished_read::{FinishedRead};
use read_outcome::{ReadOutcome};
use read_future::{ReadFuture};
use reads_in_flight::{ReadsInFlight};
use read_round::{ReadRound};
