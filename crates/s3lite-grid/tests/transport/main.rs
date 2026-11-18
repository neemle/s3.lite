//! Transport behaviour of the grid against hand-written peers: a raw websocket client that talks to a real `Manager`
//! (frames the test chooses, malformed ones included) and a raw websocket server that a real `Manager` dials. Both run
//! over loopback TCP in this process.
mod admission;
mod client_side;
mod dialing;
mod edges;
mod faults;
mod mux;
mod server_side;
mod support;
mod tracing;
