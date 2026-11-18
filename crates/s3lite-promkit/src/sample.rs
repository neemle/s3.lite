#![allow(clippy::new_ret_no_self)] #![warn(unused_must_use)]
use prometheus::core::{Collector, Desc};
use prometheus::proto::{Counter, Gauge, LabelPair, Metric, MetricFamily, MetricType};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A source of samples that is produced asynchronously on every scrape (peer fan-out and the like).
#[async_trait::async_trait]
pub trait SampleSource: Send + Sync {
    async fn samples(&self) -> Vec<Sample>;
}

/// The value kind of a const sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Counter,
    Gauge,
}

/// One const metric: fully qualified name, help, kind, labels and the value.
#[derive(Debug, Clone)]
pub struct Sample {
    pub name: String,
    pub help: String,
    pub kind: Kind,
    pub labels: Vec<(String, String)>,
    pub value: f64,
}

/// Joins the non-empty parts with `_` (the fully qualified metric name).
pub fn fq_name(namespace: &str, subsystem: &str, name: &str) -> String {
    let parts: Vec<&str> = [namespace, subsystem, name].into_iter().filter(|p| !p.is_empty()).collect();
    parts.join("_")
}

impl Sample {
    pub fn new(name: impl Into<String>, help: impl Into<String>, kind: Kind, value: f64) -> Sample {
        Sample { name: name.into(), help: help.into(), kind, labels: Vec::new(), value }
    }

    pub fn gauge(name: impl Into<String>, help: impl Into<String>, value: f64) -> Sample {
        Sample::new(name, help, Kind::Gauge, value)
    }

    pub fn counter(name: impl Into<String>, help: impl Into<String>, value: f64) -> Sample {
        Sample::new(name, help, Kind::Counter, value)
    }

    /// Adds one label.
    pub fn label(mut self, name: impl Into<String>, value: impl Into<String>) -> Sample {
        self.labels.push((name.into(), value.into()));
        self
    }

    /// Adds label names zipped with label values (extra values or names are ignored).
    pub fn labels<N: AsRef<str>, V: AsRef<str>>(mut self, names: &[N], values: &[V]) -> Sample {
        for (n, v) in names.iter().zip(values) {
            self.labels.push((n.as_ref().to_string(), v.as_ref().to_string()));
        }
        self
    }

    /// Adds constant labels from a map.
    pub fn const_labels(mut self, labels: &HashMap<String, String>) -> Sample {
        self.labels.extend(labels.iter().map(|(k, v)| (k.clone(), v.clone())));
        self
    }

    /// Checks the Prometheus naming rules (metric name, label names unique and valid, non-empty help).
    pub fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name, true) {
            return Err(format!("invalid metric name {:?}", self.name));
        }
        if self.help.is_empty() {
            return Err(format!("empty help string for {}", self.name));
        }
        let mut seen = std::collections::HashSet::new();
        for (n, _) in &self.labels {
            if !valid_name(n, false) || n.starts_with("__") || !seen.insert(n.as_str()) {
                return Err(format!("invalid or duplicate label name {:?} in {}", n, self.name));
            }
        }
        Ok(())
    }

    fn to_metric(&self) -> Metric {
        let mut pairs: Vec<LabelPair> = self.labels.iter().map(|(n, v)| label_pair(n, v)).collect();
        pairs.sort_by(|a, b| a.name().cmp(b.name()));
        let mut m = Metric::default();
        m.set_label(pairs);
        match self.kind {
            Kind::Counter => m.set_counter(counter(self.value)),
            Kind::Gauge => m.set_gauge(gauge(self.value)),
        }
        m
    }
}

fn valid_name(text: &str, colon: bool) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || (colon && c == ':');
    text.chars().next().is_some_and(|c| !c.is_ascii_digit()) && text.chars().all(ok)
}

fn label_pair(name: &str, value: &str) -> LabelPair {
    let mut lp = LabelPair::default();
    lp.set_name(name.to_string());
    lp.set_value(value.to_string());
    lp
}

fn counter(v: f64) -> Counter {
    let mut c = Counter::default();
    c.set_value(v);
    c
}

fn gauge(v: f64) -> Gauge {
    let mut g = Gauge::default();
    g.set_value(v);
    g
}

/// Groups samples into metric families by name (sorted by name; the help and kind of the first sample win).
/// Samples that break the naming rules are dropped (see [`Sample::validate`]).
pub fn families(samples: Vec<Sample>) -> Vec<MetricFamily> {
    let mut by_name: BTreeMap<String, (MetricFamily, Vec<Metric>)> = BTreeMap::new();
    for s in samples.into_iter().filter(|s| s.validate().is_ok()) {
        let entry = by_name.entry(s.name.clone()).or_insert_with(|| (new_family(&s), Vec::new()));
        entry.1.push(s.to_metric());
    }
    by_name
        .into_values()
        .map(|(mut mf, metrics)| {
            mf.set_metric(metrics);
            mf
        })
        .collect()
}

fn new_family(s: &Sample) -> MetricFamily {
    let mut mf = MetricFamily::default();
    mf.set_name(s.name.clone());
    mf.set_help(s.help.clone());
    mf.set_field_type(match s.kind {
        Kind::Counter => MetricType::COUNTER,
        Kind::Gauge => MetricType::GAUGE,
    });
    mf
}

type Source = Box<dyn Fn() -> Vec<Sample> + Send + Sync>;

/// A collector whose samples are produced on every scrape. It registers one placeholder descriptor
/// (the registry then performs no per-sample consistency checks, like a Go unchecked collector).
pub struct Unchecked {
    desc: Desc,
    source: Source,
}

impl Unchecked {
    /// `name` / `help` form the placeholder descriptor and must be unique per registry.
    pub fn new(name: &str, help: &str, source: impl Fn() -> Vec<Sample> + Send + Sync + 'static) -> anyhow::Result<Unchecked> {
        let desc = Desc::new(name.to_string(), help.to_string(), Vec::new(), HashMap::new())?;
        Ok(Unchecked { desc, source: Box::new(source) })
    }
}

impl Collector for Unchecked {
    fn desc(&self) -> Vec<&Desc> {
        vec![&self.desc]
    }

    fn collect(&self) -> Vec<MetricFamily> {
        families((self.source)())
    }
}

/// An `Arc` of a collector as a collector (the registry takes ownership of a `Box<dyn Collector>`).
pub struct Shared<C>(pub Arc<C>);

impl<C> Clone for Shared<C> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<C: Collector> Collector for Shared<C> {
    fn desc(&self) -> Vec<&Desc> {
        self.0.desc()
    }

    fn collect(&self) -> Vec<MetricFamily> {
        self.0.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fq_name_skips_empty_parts() {
        assert_eq!(fq_name("srv", "", "up"), "srv_up");
        assert_eq!(fq_name("", "", "go_info"), "go_info");
        assert_eq!(fq_name("a", "b", "c"), "a_b_c");
    }

    #[test]
    fn families_group_by_name_and_sort_labels() {
        let s = vec![
            Sample::gauge("b_total", "B", 2.0).label("z", "1").label("a", "2"),
            Sample::gauge("a_total", "A", 1.0),
            Sample::gauge("b_total", "ignored", 3.0).label("a", "x"),
        ];
        let f = families(s);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].name(), "a_total");
        assert_eq!(f[1].help(), "B");
        let names: Vec<&str> = f[1].get_metric()[0].get_label().iter().map(prometheus::proto::LabelPair::name).collect();
        assert_eq!(names, ["a", "z"]);
        assert_eq!(f[1].get_metric().len(), 2);
    }
}
