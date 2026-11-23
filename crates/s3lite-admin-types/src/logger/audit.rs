use s3lite_time::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;



/// ObjectVersion object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectVersion {
    #[serde(rename = "objectName")]
    pub object_name: String,
    #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
    pub version_id: String,
}

/// EntryAPI is the anonymous `API` struct of Entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryAPI {
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
    pub object: String,
    #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectVersion>,
    #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(rename = "statusCode", skip_serializing_if = "is_zero_i32")]
    pub status_code: i32,
    #[serde(rename = "rx")]
    pub input_bytes: i64,
    #[serde(rename = "tx")]
    pub output_bytes: i64,
    #[serde(rename = "txHeaders", skip_serializing_if = "is_zero_i64")]
    pub header_bytes: i64,
    #[serde(rename = "timeToFirstByte", skip_serializing_if = "String::is_empty")]
    pub time_to_first_byte: String,
    #[serde(rename = "timeToFirstByteInNS", skip_serializing_if = "String::is_empty")]
    pub time_to_first_byte_in_ns: String,
    #[serde(rename = "timeToResponse", skip_serializing_if = "String::is_empty")]
    pub time_to_response: String,
    #[serde(rename = "timeToResponseInNS", skip_serializing_if = "String::is_empty")]
    pub time_to_response_in_ns: String,
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}
fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

/// Entry - audit entry logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
    pub deployment_id: String,
    #[serde(rename = "siteName", skip_serializing_if = "String::is_empty")]
    pub site_name: String,
    #[serde(rename = "time")]
    pub time: Timestamp,
    #[serde(rename = "event")]
    pub event: String,
    // Class of audit message - S3, admin ops, bucket management
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub type_: String,
    // Trigger: "incoming" / "internal" / ...
    #[serde(rename = "trigger")]
    pub trigger: String,
    #[serde(rename = "api")]
    pub api: EntryAPI,
    #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
    pub remote_host: String,
    #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
    pub user_agent: String,
    #[serde(rename = "requestPath", skip_serializing_if = "String::is_empty")]
    pub req_path: String,
    #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
    pub req_host: String,
    #[serde(rename = "requestClaims", skip_serializing_if = "HashMap::is_empty")]
    pub req_claims: HashMap<String, serde_json::Value>,
    #[serde(rename = "requestQuery", skip_serializing_if = "HashMap::is_empty")]
    pub req_query: HashMap<String, String>,
    #[serde(rename = "requestHeader", skip_serializing_if = "HashMap::is_empty")]
    pub req_header: HashMap<String, String>,
    #[serde(rename = "responseHeader", skip_serializing_if = "HashMap::is_empty")]
    pub resp_header: HashMap<String, String>,
    #[serde(rename = "tags", skip_serializing_if = "HashMap::is_empty")]
    pub tags: HashMap<String, serde_json::Value>,
    #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "parentUser", skip_serializing_if = "String::is_empty")]
    pub parent_user: String,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            version: String::new(),
            deployment_id: String::new(),
            site_name: String::new(),
            time: Timestamp::default(),
            event: String::new(),
            type_: String::new(),
            trigger: String::new(),
            api: EntryAPI::default(),
            remote_host: String::new(),
            request_id: String::new(),
            user_agent: String::new(),
            req_path: String::new(),
            req_host: String::new(),
            req_claims: HashMap::new(),
            req_query: HashMap::new(),
            req_header: HashMap::new(),
            resp_header: HashMap::new(),
            tags: HashMap::new(),
            access_key: String::new(),
            parent_user: String::new(),
            error: String::new(),
        }
    }
}
