//! PORT OF go-src/internal/config/dns/store.go (53 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Error - DNS related errors error.
#[derive(Debug)]
pub struct Error {
    pub Bucket: String,
    pub Err: anyhow::Error,
}

// ErrInvalidBucketName for buckets with invalid name
#[derive(Debug)]
pub struct ErrInvalidBucketName(pub Error);

impl std::fmt::Display for ErrInvalidBucketName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let e = &self.0;
        write!(f, "{}", e.Bucket.clone() + " invalid bucket name error: " + &e.Err.to_string())
    }
}
impl std::error::Error for ErrInvalidBucketName {}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", "dns related error: ".to_string() + &self.Err.to_string())
    }
}
impl std::error::Error for Error {}

// ErrBucketConflict for buckets that already exist
#[derive(Debug)]
pub struct ErrBucketConflict(pub Error);

impl std::fmt::Display for ErrBucketConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let e = &self.0;
        write!(f, "{}", e.Bucket.clone() + " bucket conflict error: " + &e.Err.to_string())
    }
}
impl std::error::Error for ErrBucketConflict {}

// Store dns record store
#[async_trait::async_trait]
pub trait Store: Send + Sync {
    async fn Put(&self, bucket: &str) -> Result<()>;
    async fn Get(&self, bucket: &str) -> Result<Vec<SrvRecord>>;
    async fn Delete(&self, bucket: &str) -> Result<()>;
    async fn List(&self) -> Result<HashMap<String, Vec<SrvRecord>>>;
    async fn DeleteRecord(&self, record: SrvRecord) -> Result<()>;
    async fn Close(&self) -> Result<()>;
    fn String(&self) -> String;
}
