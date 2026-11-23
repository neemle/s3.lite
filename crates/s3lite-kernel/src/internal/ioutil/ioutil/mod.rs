//! PORT OF go-src/internal/ioutil/ioutil.go (471 lines)

#![warn(unused_must_use)]

mod io_read_closer;
mod io_writer;
mod io_write_closer;
mod copy_deadline;
mod read_chunk;
mod constants;
mod aligned_byte_pool;
mod ioret;
mod deadline_worker;
mod deadline_writer;
mod skip_reader;
mod writer_only;
mod chunk_write;

pub use io_read_closer::IoReadCloser;
pub use io_writer::IoWriter;
pub use io_write_closer::IoWriteCloser;
pub use copy_deadline::{
    copy, copy_aligned, copy_with_alignment, io_copy_buffer, io_read_full, new_aligned_byte_pool,
    new_deadline_worker, new_deadline_writer, new_skip_reader, os_mode, os_same_file, same_file,
    with_deadline,
};
pub(crate) use copy_deadline::into_result;
pub use read_chunk::safe_close;
pub use constants::{
    DEADLINE_WORK_PANICS, DIRECTIO_ALIGN_SIZE, LARGE_BLOCK, MAX_DEADLINE_WORK_PANIC_STACKS,
    MEDIUM_BLOCK, O_DIRECT_POOL_LARGE, O_DIRECT_POOL_MEDIUM, O_DIRECT_POOL_SMALL, SMALL_BLOCK,
};
pub use aligned_byte_pool::AlignedBytePool;
pub(crate) use ioret::Ioret;
pub use deadline_worker::DeadlineWorker;
pub use deadline_writer::DeadlineWriter;
pub(crate) use skip_reader::SkipReader;
pub use writer_only::WriterOnly;
pub use s3lite_rt::io::IoCloser;

use read_chunk::{read_chunk, write_chunk};
use chunk_write::{ChunkWrite};
