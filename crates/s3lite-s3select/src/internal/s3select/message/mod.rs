//! PORT OF go-src/internal/s3select/message.go (449 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod bytes_buffer;
mod message_len;
mod constants;
mod progress_source;
mod items;
mod message_writer;

pub(crate) use bytes_buffer::BytesBuffer;
pub(crate) use message_len::{
    gen_message, new_error_message, new_message_writer, new_progress_message, new_records_message,
    new_stats_message, payload_len_for_msg_len, total_byte_length,
};
pub(crate) use constants::{
    BUF_LENGTH, CONTINUATION_MESSAGE, END_MESSAGE, MAX_RECORD_MESSAGE_LENGTH, PROGRESS_HEADER,
    RECORDS_HEADER, STATS_HEADER,
};
pub(crate) use progress_source::ProgressSource;
pub(crate) use message_writer::MessageWriter;

use message_len::{next_progress_tick};
