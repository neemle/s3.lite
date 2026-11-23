use serde::{Deserialize, Serialize};
use crate::internal::event;

// RedisAccessEvent holds event log data and timestamp
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct RedisAccessEvent {
    #[serde(rename = "Event")]
    pub event: Vec<event::Event>,
    #[serde(rename = "EventTime")]
    pub event_time: String,
}
