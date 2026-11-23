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
pub(crate) use message_len::{new_message_writer, payload_len_for_msg_len};
pub(crate) use progress_source::ProgressSource;
pub(crate) use message_writer::MessageWriter;

