//! Wire-format vectors for the internode grid (internal/grid).
//!
//! DERIVED, NOT CAPTURED: no Go toolchain ran. Every expected byte string below was assembled by hand from the Go
//! sources in go-src/internal/grid (msg.go for the types, msg_gen.go for the generated tinylib/msgp encoders,
//! connection.go / manager.go for the frames and the handshake) and from the tinylib/msgp encoding rules (smallest
//! unsigned width, bin for []byte, str for string, time.Time as extension 5 with i64 seconds + u32 nanoseconds) and
//! RFC 6455 for the websocket frame header and the opening handshake. The comments say which Go line each vector
//! comes from. A capture from a real Go node can replace any of them without changing the tests.

mod message_connect;
mod are_assert;
mod client_checks;
mod constants;

use message_connect::{hex, hx, t0};
use constants::{T_EXT};
