//! PORT OF go-src/internal/s3select/json/preader.go (266 lines)

#![warn(unused_must_use)]

mod shared_rc;
mod p_reader;
mod queue_item;
mod splitter;
mod block_parser;
mod next_read;
mod constants;

pub(crate) use p_reader::PReader;
pub(crate) use queue_item::QueueItem;
pub(crate) use next_read::{new_p_reader, next_split};
pub(crate) use constants::{JSON_SPLIT_SIZE, MAX_CHARS_PER_RECORD};

use shared_rc::{SharedRC};
use splitter::{Splitter};
use block_parser::{BlockParser};
