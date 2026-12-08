//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod compress;
pub use compress::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
