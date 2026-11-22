//! Items lowered out of `cmd/http_stats/part_01_conn_stats` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use std::collections::HashMap;
use crate::cmd::ServerConnStats;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

// connStats - Network statistics
// Count total input/output transferred bytes during
// the server's life.
#[derive(Debug, Default)]
pub struct ConnStats {
    pub internode_input_bytes: AtomicU64,
    pub internode_output_bytes: AtomicU64,
    pub s3_input_bytes: AtomicU64,
    pub s3_output_bytes: AtomicU64,
}

impl ConnStats {
    // Increase internode total input bytes
    pub fn inc_internode_input_bytes(&self, n: i64) {
        self.internode_input_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase internode total output bytes
    pub fn inc_internode_output_bytes(&self, n: i64) {
        self.internode_output_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase S3 total input bytes
    pub fn inc_s3_input_bytes(&self, n: i64) {
        self.s3_input_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase S3 total output bytes
    pub fn inc_s3_output_bytes(&self, n: i64) {
        self.s3_output_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Return connection stats (total input/output bytes and total s3 input/output bytes)
    pub fn to_server_conn_stats(&self) -> ServerConnStats {
        ServerConnStats {
            internode_input_bytes: self.internode_input_bytes.load(Ordering::SeqCst), // Traffic internode received
            internode_output_bytes: self.internode_output_bytes.load(Ordering::SeqCst), // Traffic internode sent
            s3_input_bytes: self.s3_input_bytes.load(Ordering::SeqCst), // Traffic S3 received
            s3_output_bytes: self.s3_output_bytes.load(Ordering::SeqCst), // Traffic S3 sent
            ..Default::default()
        }
    }
}

// Prepare new ConnStats structure
pub fn new_conn_stats() -> Arc<ConnStats> {
    Arc::new(ConnStats::default())
}

#[derive(Debug, Clone, Default)]
pub struct BucketS3RXTX {
    pub s3_input_bytes: u64,
    pub s3_output_bytes: u64,
}

#[derive(Debug, Default)]
pub struct BucketConnStats {
    pub stats: PLRwLock<HashMap<String, BucketS3RXTX>>,
}

pub fn new_bucket_conn_stats() -> Arc<BucketConnStats> {
    Arc::new(BucketConnStats::default())
}

#[derive(Debug, Clone, Default)]
pub struct InOutBytes {
    pub in_: u64,
    pub out: u64,
}

impl From<&BucketS3RXTX> for InOutBytes {
    fn from(traffic: &BucketS3RXTX) -> Self {
        InOutBytes { in_: traffic.s3_input_bytes, out: traffic.s3_output_bytes }
    }
}

impl BucketConnStats {
    // Increase S3 total input bytes for input bucket
    pub fn inc_s3_input_bytes(&self, bucket: &str, n: i64) {
        self.stats.write().entry(bucket.to_string()).or_default().s3_input_bytes += n as u64;
    }

    // Increase S3 total output bytes for input bucket
    pub fn inc_s3_output_bytes(&self, bucket: &str, n: i64) {
        self.stats.write().entry(bucket.to_string()).or_default().s3_output_bytes += n as u64;
    }

    // Return S3 total input bytes for input bucket
    pub fn get_s3_in_out_bytes(&self) -> Option<HashMap<String, InOutBytes>> {
        let stats = self.stats.read();

        if stats.is_empty() {
            return None;
        }

        Some(stats.iter().map(|(bucket, traffic)| (bucket.clone(), InOutBytes::from(traffic))).collect())
    }

    // Return S3 total input/output bytes for each
    pub fn get_bucket_s3_in_out_bytes(&self, buckets: &[String]) -> Option<HashMap<String, InOutBytes>> {
        let stats = self.stats.read();

        if stats.is_empty() || buckets.is_empty() {
            return None;
        }

        Some(buckets.iter().filter_map(|bucket| stats.get(bucket).map(|traffic| (bucket.clone(), InOutBytes::from(traffic)))).collect())
    }

    // delete metrics once bucket is deleted.
    pub fn delete(&self, bucket: &str) {
        self.stats.write().remove(bucket);
    }
}
