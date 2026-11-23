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
use crate::reloc::ilm::s3_location::S3Location;

// OutputLocation specifies bucket where object needs to be restored
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OutputLocation {
    #[serde(rename = "S3", default)]
    pub s3: S3Location,
}

impl OutputLocation {
// IsEmpty returns true if output location not specified.
    pub fn is_blank(&self) -> bool {
        self.s3.bucket_name == ""
    }
}
