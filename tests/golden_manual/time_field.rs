use s3lite_time::Timestamp;

// ---- Go zero time in JSON and in formatted text ----

#[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
pub(super) struct TimeField {
    #[serde(rename = "t", with = "s3lite_time::rfc3339_field")]
    pub(super) timestamp: Timestamp,
}
