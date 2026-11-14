//! vendor shim `client_model` (owner: G4) -- stand-in for github.com/prometheus/client_model/go (imported as `dto`).
//!
//! Plain data model with Go-style getters. Pointer fields (`*Histogram`, ...) are `Ptr<T>`, a newtype
//! over `Option<T>` that derefs to the Option and carries the nil-safe getters (`GetSampleCount()` ...)
//! so that `m.Histogram.GetSampleCount()` works like in Go.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MetricType {
    COUNTER = 0,
    GAUGE = 1,
    SUMMARY = 2,
    UNTYPED = 3,
    HISTOGRAM = 4,
    GAUGE_HISTOGRAM = 5,
}

impl MetricType {
    pub fn String(&self) -> &'static str {
        match self {
            MetricType::COUNTER => "COUNTER",
            MetricType::GAUGE => "GAUGE",
            MetricType::SUMMARY => "SUMMARY",
            MetricType::UNTYPED => "UNTYPED",
            MetricType::HISTOGRAM => "HISTOGRAM",
            MetricType::GAUGE_HISTOGRAM => "GAUGE_HISTOGRAM",
        }
    }
}

pub const MetricType_COUNTER: MetricType = MetricType::COUNTER;
pub const MetricType_GAUGE: MetricType = MetricType::GAUGE;
pub const MetricType_SUMMARY: MetricType = MetricType::SUMMARY;
pub const MetricType_UNTYPED: MetricType = MetricType::UNTYPED;
pub const MetricType_HISTOGRAM: MetricType = MetricType::HISTOGRAM;
pub const MetricType_GAUGE_HISTOGRAM: MetricType = MetricType::GAUGE_HISTOGRAM;

/// Ptr is a Go-style optional pointer field.
#[derive(Clone, Debug, PartialEq)]
pub struct Ptr<T>(pub Option<T>);

impl<T> Default for Ptr<T> {
    fn default() -> Self {
        Ptr(None)
    }
}
impl<T> std::ops::Deref for Ptr<T> {
    type Target = Option<T>;
    fn deref(&self) -> &Option<T> {
        &self.0
    }
}
impl<T> std::ops::DerefMut for Ptr<T> {
    fn deref_mut(&mut self) -> &mut Option<T> {
        &mut self.0
    }
}
impl<T> From<T> for Ptr<T> {
    fn from(v: T) -> Self {
        Ptr(Some(v))
    }
}
impl<T> Ptr<T> {
    pub fn Some(v: T) -> Self {
        Ptr(Some(v))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelPair {
    pub Name: Option<String>,
    pub Value: Option<String>,
}
impl LabelPair {
    pub fn GetName(&self) -> &str {
        self.Name.as_deref().unwrap_or("")
    }
    pub fn GetValue(&self) -> &str {
        self.Value.as_deref().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gauge {
    pub Value: Option<f64>,
}
impl Gauge {
    pub fn GetValue(&self) -> f64 {
        self.Value.unwrap_or(0.0)
    }
}
impl Ptr<Gauge> {
    pub fn GetValue(&self) -> f64 {
        self.0.as_ref().map(|g| g.GetValue()).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counter {
    pub Value: Option<f64>,
}
impl Counter {
    pub fn GetValue(&self) -> f64 {
        self.Value.unwrap_or(0.0)
    }
}
impl Ptr<Counter> {
    pub fn GetValue(&self) -> f64 {
        self.0.as_ref().map(|g| g.GetValue()).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Untyped {
    pub Value: Option<f64>,
}
impl Untyped {
    pub fn GetValue(&self) -> f64 {
        self.Value.unwrap_or(0.0)
    }
}
impl Ptr<Untyped> {
    pub fn GetValue(&self) -> f64 {
        self.0.as_ref().map(|g| g.GetValue()).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quantile {
    pub Quantile: Option<f64>,
    pub Value: Option<f64>,
}
impl Quantile {
    pub fn GetQuantile(&self) -> f64 {
        self.Quantile.unwrap_or(0.0)
    }
    pub fn GetValue(&self) -> f64 {
        self.Value.unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub SampleCount: Option<u64>,
    pub SampleSum: Option<f64>,
    pub Quantile: Vec<Quantile>,
}
impl Summary {
    pub fn GetSampleCount(&self) -> u64 {
        self.SampleCount.unwrap_or(0)
    }
    pub fn GetSampleSum(&self) -> f64 {
        self.SampleSum.unwrap_or(0.0)
    }
    pub fn GetQuantile(&self) -> &[Quantile] {
        &self.Quantile
    }
}
impl Ptr<Summary> {
    pub fn GetSampleCount(&self) -> u64 {
        self.0.as_ref().map(|g| g.GetSampleCount()).unwrap_or(0)
    }
    pub fn GetSampleSum(&self) -> f64 {
        self.0.as_ref().map(|g| g.GetSampleSum()).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    pub CumulativeCount: Option<u64>,
    pub UpperBound: Option<f64>,
}
impl Bucket {
    pub fn GetCumulativeCount(&self) -> u64 {
        self.CumulativeCount.unwrap_or(0)
    }
    pub fn GetUpperBound(&self) -> f64 {
        self.UpperBound.unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Histogram {
    pub SampleCount: Option<u64>,
    pub SampleSum: Option<f64>,
    pub Bucket: Vec<Bucket>,
}
impl Histogram {
    pub fn GetSampleCount(&self) -> u64 {
        self.SampleCount.unwrap_or(0)
    }
    pub fn GetSampleSum(&self) -> f64 {
        self.SampleSum.unwrap_or(0.0)
    }
    pub fn GetBucket(&self) -> &[Bucket] {
        &self.Bucket
    }
}
impl Ptr<Histogram> {
    pub fn GetSampleCount(&self) -> u64 {
        self.0.as_ref().map(|g| g.GetSampleCount()).unwrap_or(0)
    }
    pub fn GetSampleSum(&self) -> f64 {
        self.0.as_ref().map(|g| g.GetSampleSum()).unwrap_or(0.0)
    }
    pub fn GetBucket(&self) -> &[Bucket] {
        match &self.0 {
            Some(h) => &h.Bucket,
            None => &[],
        }
    }
}

static EMPTY_HISTOGRAM: Histogram = Histogram { SampleCount: None, SampleSum: None, Bucket: Vec::new() };
static EMPTY_SUMMARY: Summary = Summary { SampleCount: None, SampleSum: None, Quantile: Vec::new() };
static EMPTY_GAUGE: Gauge = Gauge { Value: None };
static EMPTY_COUNTER: Counter = Counter { Value: None };
static EMPTY_UNTYPED: Untyped = Untyped { Value: None };

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metric {
    pub Label: Vec<LabelPair>,
    pub Gauge: Ptr<Gauge>,
    pub Counter: Ptr<Counter>,
    pub Summary: Ptr<Summary>,
    pub Untyped: Ptr<Untyped>,
    pub Histogram: Ptr<Histogram>,
    pub TimestampMs: Option<i64>,
}
impl Metric {
    pub fn GetLabel(&self) -> &[LabelPair] {
        &self.Label
    }
    pub fn GetGauge(&self) -> &Gauge {
        self.Gauge.0.as_ref().unwrap_or(&EMPTY_GAUGE)
    }
    pub fn GetCounter(&self) -> &Counter {
        self.Counter.0.as_ref().unwrap_or(&EMPTY_COUNTER)
    }
    pub fn GetSummary(&self) -> &Summary {
        self.Summary.0.as_ref().unwrap_or(&EMPTY_SUMMARY)
    }
    pub fn GetUntyped(&self) -> &Untyped {
        self.Untyped.0.as_ref().unwrap_or(&EMPTY_UNTYPED)
    }
    pub fn GetHistogram(&self) -> &Histogram {
        self.Histogram.0.as_ref().unwrap_or(&EMPTY_HISTOGRAM)
    }
    pub fn GetTimestampMs(&self) -> i64 {
        self.TimestampMs.unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetricFamily {
    pub Name: Option<String>,
    pub Help: Option<String>,
    pub Type: Option<MetricType>,
    pub Metric: Vec<Metric>,
}
impl MetricFamily {
    pub fn GetName(&self) -> &str {
        self.Name.as_deref().unwrap_or("")
    }
    pub fn GetHelp(&self) -> &str {
        self.Help.as_deref().unwrap_or("")
    }
    pub fn GetType(&self) -> MetricType {
        self.Type.unwrap_or(MetricType::COUNTER)
    }
    pub fn GetMetric(&self) -> &[Metric] {
        &self.Metric
    }
}
