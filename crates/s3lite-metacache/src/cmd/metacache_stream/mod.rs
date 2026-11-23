//! PORT OF go-src/cmd/metacache-stream.go (877 lines)

#![warn(unused_must_use)]

mod constants;
mod metacache_stream_functions;
mod s2_stream_writer;
mod s2_stream_reader;
mod walk_dir_writer;
mod bytes_buffer_writer;
mod mem_sink;
mod metacache_writer_inner;
mod shared_writer_inner;
mod writer_state;
mod metacache_writer;
mod metacache_msgp_reader;
mod metacache_reader;
mod metacache_reader_read;
mod read_filter;
mod metacache_block_writer;
mod metacache_next_block_fn;
mod block_pipeline;
mod metacache_block;

pub use constants::METACACHE_STREAM_VERSION;
pub(crate) use metacache_stream_functions::{new_s2_stream_reader, new_s2_stream_writer};
pub use metacache_stream_functions::{new_metacache_block_writer, new_metacache_reader, new_metacache_writer};
pub(crate) use s2_stream_writer::S2StreamWriter;
pub(crate) use s2_stream_reader::S2StreamReader;
pub use walk_dir_writer::WalkDirWriter;
pub use bytes_buffer_writer::BytesBufferWriter;
pub use mem_sink::MemSink;
pub(crate) use metacache_writer_inner::MetacacheWriterInner;
pub use metacache_writer::MetacacheWriter;
pub(crate) use metacache_msgp_reader::MetacacheMsgpReader;
pub use metacache_reader::MetacacheReader;
pub use read_filter::ReadFilter;
pub use metacache_block_writer::MetacacheBlockWriter;
pub(crate) use metacache_next_block_fn::MetacacheNextBlockFn;
pub use metacache_block::MetacacheBlock;

use constants::{SKIP_DEPTH};
use metacache_stream_functions::{mcs_eof, mcs_eof_to_unexpected, mcs_io_err, mcs_is_eof, mcs_unexpected_eof, mcs_vre, stream_entries};
use shared_writer_inner::{SharedWriterInner};
use writer_state::{WriterState};
use block_pipeline::{BlockPipeline};
