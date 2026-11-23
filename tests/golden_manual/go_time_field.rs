use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

// ---- Go zero time in JSON and in formatted text ----

#[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
pub(super) struct GoTimeField {
    #[serde(rename = "t", with = "s3lite_time::go_json")]
    pub(super) timestamp: Timestamp,
}
