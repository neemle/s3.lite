//! The `format` setting of the database-like targets (Elasticsearch, MySQL, PostgreSQL, Redis).
use crate::internal::event;
use anyhow::{anyhow, Result};

/// How events are laid out in the target: one entry per object, updated and deleted with the object (`namespace`), or every
/// event appended as it happens (`access`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventFormat {
    Namespace,
    Access,
}

impl EventFormat {
    /// The format a setting names, in any letter case; the empty setting is the default, the namespace format.
    pub(crate) fn parse(setting: &str) -> Result<EventFormat> {
        match setting.to_lowercase().as_str() {
            "" | event::NAMESPACE_FORMAT => Ok(EventFormat::Namespace),
            event::ACCESS_FORMAT => Ok(EventFormat::Access),
            _ => Err(anyhow!("unrecognized format")),
        }
    }
}

/// The message the broker and webhook targets send for an event: the key `bucket/object` (the object name unescaped) and the
/// JSON log record that holds the event.
pub(crate) fn log_message(event_data: event::Event) -> Result<(String, Vec<u8>)> {
    let object_name = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
    let key = event_data.s3.bucket.name.clone() + "/" + &object_name;
    let record = event::Log { event_name: event_data.event_name, key: key.clone(), records: vec![event_data] };
    Ok((key, json_bytes(&record)))
}

/// The JSON text of a record the targets send. The records are structs with text keys, which always serialize.
pub(crate) fn json_bytes<T: serde::Serialize>(record: &T) -> Vec<u8> {
    serde_json::to_vec(record).expect("a record of an event serializes to JSON")
}
