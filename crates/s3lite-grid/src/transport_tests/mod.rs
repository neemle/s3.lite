//! Transport behaviour of the grid against hand-written peers: a raw websocket client that talks to a real `Manager`
//! (frames the test chooses, malformed ones included) and a raw websocket server that a real `Manager` dials. Both run
//! over loopback TCP in this process.
pub(crate) mod admission;
pub(crate) mod client_side;
pub(crate) mod dialing;
pub(crate) mod edges;
pub(crate) mod faults;
pub(crate) mod mux;
pub(crate) mod server_side;
pub(crate) mod support;
pub(crate) mod tracing;
