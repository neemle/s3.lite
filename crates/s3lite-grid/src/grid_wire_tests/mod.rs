//! Wire-format vectors for the internode grid (internal/grid).
//!
//! DERIVED, NOT CAPTURED: no reference toolchain ran. Every expected byte string below was assembled by hand from
//! the reference sources in internal/grid (for the types, for the generated tinylib/msgp encoders, / for the frames
//! and the handshake) and from the tinylib/msgp encoding rules (smallest unsigned width, bin for []byte, str for
//! string, time.Time as extension 5 with i64 seconds + u32 nanoseconds) and RFC 6455 for the websocket frame header
//! and the opening handshake. The comments say which reference line each vector comes from. A capture from a
//! reference node can replace any of them without changing the tests.

pub(crate) mod message_connect;
pub(crate) mod are_assert;
pub(crate) mod client_checks;
pub(crate) mod constants;

