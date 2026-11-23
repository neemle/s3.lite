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

//go:generate stringer -type lcEventSrc -trimprefix lcEventSrc_ $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LcEventSrc(pub u8);

impl LcEventSrc {
/// The name of the source (the stringer table of the Go type); an unknown number is spelled `lcEventSrc(n)`.
    pub fn string(&self) -> String {
        let name = match self.0 {
            0 => "None",
            1 => "Heal",
            2 => "Scanner",
            3 => "Decom",
            4 => "Rebal",
            5 => "s3HeadObject",
            6 => "s3GetObject",
            7 => "s3ListObjects",
            8 => "s3PutObject",
            9 => "s3CopyObject",
            10 => "s3CompleteMultipartUpload",
            other => return format!("lcEventSrc({other})"),
        };
        name.to_string()
    }
}
