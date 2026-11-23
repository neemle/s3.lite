use s3lite_xmlio as xml;
use serde::Deserialize;
use crate::reloc::ilm::RestoreRequestType;
use crate::reloc::ilm::OutputLocation;
use crate::reloc::ilm::SelectParameters;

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
