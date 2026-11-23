use crate::s3_client::pkg::set;
use crate::site_replication::replicated_expiry::is_replicated;
use crate::site_replication::bucket_config_source::BucketConfigSource;

/// What the sites report for one bucket configuration that is compared by its content (tags, object lock, SSE, versioning):
/// the distinct contents and which sites have it.
pub(super) struct ContentTally {
    pub(super) present: Vec<bool>,
    pub(super) count: i32,
    pub(super) distinct: set::StringSet,
}

impl ContentTally {
pub(super) fn new(site_count: usize) -> Self {
        Self { present: vec![false; site_count], count: 0, distinct: set::new_string_set() }
    }

fn record(&mut self, site_index: usize, content: &[u8]) {
        self.present[site_index] = true;
        self.count += 1;
        let content = String::from_utf8_lossy(content).to_string();
        if !self.distinct.includes(&content) {
            self.distinct.add_entry(content);
        }
    }

pub(super) fn record_encoded(&mut self, site_index: usize, encoded: Option<&String>, config_type: &str, source: &BucketConfigSource<'_>) {
        if let Some(document) = encoded.and_then(|encoded| source.decode(config_type, encoded)) {
            self.record(site_index, &document);
        }
    }

pub(super) fn mismatch(&self, site_count: i32) -> bool {
        !is_replicated(self.count, site_count, &self.distinct)
    }
}
