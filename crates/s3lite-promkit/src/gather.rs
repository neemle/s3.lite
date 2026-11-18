#![allow(clippy::new_ret_no_self)] #![warn(unused_must_use)]
use anyhow::Result;
use prometheus::proto::MetricFamily;
use prometheus::{Encoder, Registry, TextEncoder};
use std::collections::BTreeMap;

/// The content type of the Prometheus text exposition format 0.0.4.
pub const TEXT_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// Anything that yields metric families (a registry, or a merge of registries).
pub trait Gather: Send + Sync {
    fn gather(&self) -> Vec<MetricFamily>;
}

impl Gather for Registry {
    fn gather(&self) -> Vec<MetricFamily> {
        Registry::gather(self)
    }
}

impl<G: Gather + ?Sized> Gather for std::sync::Arc<G> {
    fn gather(&self) -> Vec<MetricFamily> {
        (**self).gather()
    }
}

/// Gathers every source and merges families of the same name (metrics appended, sorted by family name).
pub fn gather_all(sources: &[&dyn Gather]) -> Vec<MetricFamily> {
    merge(sources.iter().map(|gatherer| gatherer.gather()).collect())
}

/// Merges family lists: families of the same name get their metrics appended; the result is sorted by family name.
pub fn merge(lists: Vec<Vec<MetricFamily>>) -> Vec<MetricFamily> {
    let mut by_name: BTreeMap<String, MetricFamily> = BTreeMap::new();
    for mut mf in lists.into_iter().flatten() {
        match by_name.get_mut(mf.name()) {
            Some(existing) => existing.mut_metric().extend(mf.take_metric()),
            None => {
                by_name.insert(mf.name().to_string(), mf);
            }
        }
    }
    by_name.into_values().collect()
}

/// Encodes families in the Prometheus text format 0.0.4.
pub fn encode_text(mfs: &[MetricFamily]) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    TextEncoder::new().encode(mfs, &mut buffer)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{families, Sample};

    struct Fixed(Vec<Sample>);
    impl Gather for Fixed {
        fn gather(&self) -> Vec<MetricFamily> {
            families(self.0.clone())
        }
    }

    #[test]
    fn merge_and_encode() {
        let first = Fixed(vec![Sample::counter("x_total", "X help", 1.0).label("k", "v")]);
        let second = Fixed(vec![Sample::counter("x_total", "X help", 2.0).label("k", "w"), Sample::gauge("y", "Y", 3.5)]);
        let text = String::from_utf8(encode_text(&gather_all(&[&first, &second])).unwrap()).unwrap();
        let want = "# HELP x_total X help\n# TYPE x_total counter\nx_total{k=\"v\"} 1\nx_total{k=\"w\"} 2\n# HELP y Y\n# TYPE y gauge\ny 3.5\n";
        assert_eq!(text, want);
    }
}
