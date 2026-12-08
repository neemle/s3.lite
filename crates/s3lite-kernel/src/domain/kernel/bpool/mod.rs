//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod bpool;
pub use bpool::*;
mod pool;
pub use pool::*;

#[cfg(test)]
mod tests;
