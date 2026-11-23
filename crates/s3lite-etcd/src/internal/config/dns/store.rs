//! PORT OF go-src/internal/config/dns/store.go (53 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::config::dns::types::SrvRecord;
use crate::prelude::Result;
use std::collections::HashMap;
use base64::Engine as _;

// Error - DNS related errors error.
#[derive(Debug)]
pub struct Error {
    pub bucket: String,
    pub err: anyhow::Error,
}

// ErrInvalidBucketName for buckets with invalid name
#[derive(Debug)]
pub struct ErrInvalidBucketName(pub Error);

impl std::fmt::Display for ErrInvalidBucketName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = &self.0;
        write!(f, "{}", inner.bucket.clone() + " invalid bucket name error: " + &inner.err.to_string())
    }
}
impl std::error::Error for ErrInvalidBucketName {}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", "dns related error: ".to_string() + &self.err.to_string())
    }
}
impl std::error::Error for Error {}

// ErrBucketConflict for buckets that already exist
#[derive(Debug)]
pub struct ErrBucketConflict(pub Error);

impl std::fmt::Display for ErrBucketConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = &self.0;
        write!(f, "{}", inner.bucket.clone() + " bucket conflict error: " + &inner.err.to_string())
    }
}
impl std::error::Error for ErrBucketConflict {}

// Store dns record store
#[async_trait::async_trait]
pub trait Store: Send + Sync {
    async fn put(&self, bucket: &str) -> Result<()>;
    async fn get_value(&self, bucket: &str) -> Result<Vec<SrvRecord>>;
    async fn delete(&self, bucket: &str) -> Result<()>;
    async fn list_all(&self) -> Result<HashMap<String, Vec<SrvRecord>>>;
    async fn delete_record(&self, record: SrvRecord) -> Result<()>;
    async fn close(&self) -> Result<()>;
    fn string(&self) -> String;
}
