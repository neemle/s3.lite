//! The websocket layer on its own: the opening handshake texts, the frame reader over in-memory streams and the
//! connection that replays what was read before the upgrade.
use s3lite_grid::internal::grid::*;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

#[path = "websocket/websocket_upgrade.rs"]
mod websocket_upgrade;
#[path = "websocket/websocket_frames.rs"]
mod websocket_frames;
