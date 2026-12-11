//! The websocket layer on its own: the opening handshake texts, the frame reader over in-memory streams and the
//! connection that replays what was read before the upgrade.
use crate::internal::grid::*;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

mod websocket_upgrade;
mod websocket_frames;
