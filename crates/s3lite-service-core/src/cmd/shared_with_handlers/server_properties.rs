use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerProperties {
    #[serde(rename = "uptime")]
    pub uptime: i64,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "commitID")]
    pub commit_id: String,
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "region")]
    pub region: String,
    #[serde(rename = "sqsARN")]
    pub sqsarn: Vec<String>,
}
