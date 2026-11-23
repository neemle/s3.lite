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

// SelectParameters specifies sql select parameters
// The embedded s3select.S3Select is shared (Arc): it is immutable once parsed and cannot be deep-cloned.
#[derive(Clone)]
pub struct SelectParameters {
    // embedded s3select.S3Select
    pub s3_select: Arc<s3select::SelectRequest>,
}

impl std::ops::Deref for SelectParameters {
    type Target = s3select::SelectRequest;
    fn deref(&self) -> &s3select::SelectRequest {
        &self.s3_select
    }
}

impl std::fmt::Debug for SelectParameters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectParameters")
            .field("Expression", &self.s3_select.expression)
            .field("ExpressionType", &self.s3_select.expression_type)
            .finish()
    }
}

impl<'de> Deserialize<'de> for SelectParameters {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = s3select::SubS3Select::deserialize(deserializer)?;
        let sel = s3select::SelectRequest::from_sub(sub).map_err(serde::de::Error::custom)?;
        Ok(SelectParameters { s3_select: Arc::new(sel) })
    }
}

impl SelectParameters {
// IsEmpty returns true if no select parameters set
    pub fn is_blank(this: &Option<SelectParameters>) -> bool {
        this.is_none()
    }
}

impl SelectParameters {

}
