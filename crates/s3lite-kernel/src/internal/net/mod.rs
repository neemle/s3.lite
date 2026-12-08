//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod net;
pub use net::*;
mod netdev;
pub use netdev::*;
