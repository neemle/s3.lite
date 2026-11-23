use serde::Serialize;
use crate::internal::event;

#[cfg(feature = "redis")]
#[derive(Serialize)]
pub(super) struct RedisRecords {
    #[serde(rename = "Records")]
    pub(super) records: Vec<event::Event>,
}
