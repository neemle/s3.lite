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
use crate::reloc::ilm::restore_request_type::RestoreRequestType;
use crate::reloc::ilm::output_location::OutputLocation;
use crate::reloc::ilm::select_parameters::SelectParameters;

// RestoreObjectRequest - xml to restore a transitioned object
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "RestoreRequest")]
pub struct RestoreObjectRequest {
    #[serde(skip)]
    pub xml_name: xml::Name, // `xml:"http://s3.amazonaws.com/doc/2006-03-01/ RestoreRequest" json:"-"`
    #[serde(rename = "Days", default)]
    pub days: i32,
    #[serde(rename = "Type", default)]
    pub type_: RestoreRequestType,
    #[serde(rename = "Tier", default)]
    pub tier: String,
    #[serde(rename = "Description", default)]
    pub description: String,
    #[serde(rename = "SelectParameters", default)]
    pub select_parameters: Option<SelectParameters>,
    #[serde(rename = "OutputLocation", default)]
    pub output_location: OutputLocation,
}
