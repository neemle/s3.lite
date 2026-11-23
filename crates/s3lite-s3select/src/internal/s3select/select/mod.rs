//! PORT OF go-src/internal/s3select/select.go (782 lines)

#![warn(unused_must_use)]

mod request_xml;
#[cfg(test)]
mod object_reader_tests;

mod record_reader;
mod read_closer;
mod compression_type;
mod constants;
mod input_format;
mod input_serialization;
mod sub_input_serialization;
mod output_format;
mod output_serialization;
mod sub_output_serialization;
mod request_progress;
mod scan_range_args;
mod scan_range;
mod select_request;
mod sub_s3_select;
mod option_impls;
mod s3_select;
mod step;
mod row_flow;
mod eval_queue;
mod read_seek_closer;
mod shared_read_seek_closer;
mod limited_reader;
mod limited_read_closer;
mod object_segment_reader_fn;
mod object_read_seek_closer;

pub use record_reader::RecordReader;
pub(crate) use read_closer::{new_limited_read_closer, new_parquet_reader, scan_start, stats_of};
pub use read_closer::{new_object_read_seek_closer, new_s3_select};
pub(crate) use compression_type::CompressionType;
pub(crate) use constants::{BUF_POOL, LEGACY_XML_NAME, MAX_RECORD_SIZE};
pub use constants::PARQUET_SUPPORT;
pub(crate) use input_format::InputFormat;
pub(crate) use input_serialization::InputSerialization;
pub(crate) use sub_input_serialization::SubInputSerialization;
pub(crate) use output_format::OutputFormat;
pub(crate) use output_serialization::OutputSerialization;
pub(crate) use sub_output_serialization::SubOutputSerialization;
pub(crate) use request_progress::RequestProgress;
pub(crate) use scan_range_args::ScanRangeArgs;
pub(crate) use scan_range::ScanRange;
pub use select_request::SelectRequest;
pub use sub_s3_select::SubS3Select;
pub use s3_select::S3Select;
pub use read_seek_closer::ReadSeekCloser;
pub(crate) use shared_read_seek_closer::SharedReadSeekCloser;
pub(crate) use limited_reader::LimitedReader;
pub(crate) use limited_read_closer::LimitedReadCloser;
pub(crate) use object_segment_reader_fn::ObjectSegmentReaderFn;
pub use object_read_seek_closer::ObjectReadSeekCloser;

use read_closer::{errors_is_compressor_err};
use step::{Step};
use row_flow::{RowFlow};
use eval_queue::{EvalQueue};
