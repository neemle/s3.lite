//! Shared imports for every file of the crate.
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
