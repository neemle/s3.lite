#![warn(unused_must_use)]
use anyhow::Result;
use prometheus::proto::MetricFamily;
use prometheus::{Encoder, Registry, TextEncoder};
use std::collections::BTreeMap;

/// The content type of the Prometheus text exposition format 0.0.4.
pub const TEXT_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// Anything that yields metric families.
pub trait Gather: Send + Sync {
    fn gather(&self) -> Vec<MetricFamily>;
}

impl Gather for Registry {
    fn gather(&self) -> Vec<MetricFamily> {
        Registry::gather(self)
    }
}

/// Merges family lists: families of the same name get their metrics appended; the result is sorted by family name.
pub fn merge(lists: Vec<Vec<MetricFamily>>) -> Vec<MetricFamily> {
    let mut by_name: BTreeMap<String, MetricFamily> = BTreeMap::new();
    for mut family in lists.into_iter().flatten() {
        match by_name.get_mut(family.name()) {
            Some(existing) => existing.mut_metric().extend(family.take_metric()),
            None => {
                by_name.insert(family.name().to_string(), family);
            }
        }
    }
    by_name.into_values().collect()
}

/// Encodes families in the Prometheus text format 0.0.4.
pub fn encode_text(families: &[MetricFamily]) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    TextEncoder::new().encode(families, &mut buffer)?;
    Ok(buffer)
}
