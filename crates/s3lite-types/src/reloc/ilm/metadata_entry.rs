use s3lite_xmlio as xml;
use s3lite_bucket_rules::internal::bucket::encryption as sse;
use s3lite_http::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;

// MetadataEntry denotes name and value.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MetadataEntry {
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}
