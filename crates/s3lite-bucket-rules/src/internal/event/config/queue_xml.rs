use crate::internal::event::arn::ARN;
use crate::internal::event::name::Name;
use serde::Deserialize;
use crate::internal::event::config::S3Key;

// quick-xml cannot deserialize through `#[serde(flatten)]` (lists and nested elements fail), so the embedded
// `common` struct of the reference is read through this flat mirror.
#[derive(Deserialize)]
#[serde(rename = "queueXML")]
pub(super) struct QueueXML {
    #[serde(rename = "Id", default)]
    pub(super) id: String,
    #[serde(rename = "Filter", default)]
    pub(super) filter: S3Key,
    #[serde(rename = "Event", default)]
    pub(super) events: Vec<Name>,
    #[serde(rename = "Queue", default)]
    pub(super) arn: ARN,
}
