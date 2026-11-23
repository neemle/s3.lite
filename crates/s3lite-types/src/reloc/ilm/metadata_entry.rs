use serde::Deserialize;

// MetadataEntry denotes name and value.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MetadataEntry {
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}
