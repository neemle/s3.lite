//! The gate of native restore: every other server of the cluster must answer that it speaks the protocol, on the connection
//! it was asked on, before a restore may start.

mod scripted_peer;
mod scripted_gate;
mod server_that;

