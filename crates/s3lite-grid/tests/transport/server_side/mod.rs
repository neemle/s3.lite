//! A raw websocket client against a real manager: what the server does with frames and messages it should not get.

mod ends_connection;
mod assert_sequence;

use ends_connection::{assert_echo, assert_input_on_a_stream_that_takes_none_is_refused, assert_stream_acknowledges_answers_and_ends, register_counting_stream, register_echo};
