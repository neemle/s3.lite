use serde::{Deserialize, Serialize};

// lockRequesterInfo stores various info from the client for each lock that is requested.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "lockRequesterInfo")]
pub struct LockRequesterInfo {
    #[serde(rename = "Name")]
    pub name: String,            // name of the resource lock was requested for
    #[serde(rename = "Writer")]
    pub writer: bool,            // Bool whether write or read lock.
    #[serde(rename = "UID")]
    pub uid: String,             // UID to uniquely identify request of client.
    #[serde(rename = "Timestamp")]
    pub timestamp: i64,          // Timestamp set at the time of initialization.
    #[serde(rename = "TimeLastRefresh")]
    pub time_last_refresh: i64,    // Timestamp for last lock refresh.
    #[serde(rename = "Source")]
    pub source: String,          // Contains line, function and filename requesting the lock.
    #[serde(rename = "Group")]
    pub group: bool,             // indicates if it was a group lock.
    #[serde(rename = "Owner")]
    pub owner: String,           // Owner represents the UUID of the owner who originally requested the lock.
    #[serde(rename = "Quorum")]
    pub quorum: i64,             // Quorum represents the quorum required for this lock to be active.
}
