//! Crate-private shorthand shared by the module files (the s3client subset of the former
//! monolith prelude: std / anyhow / serde / base64 and the Go `time` method traits).
pub type Error = anyhow::Error;
pub(crate) type Result<T> = std::result::Result<T, Error>;
