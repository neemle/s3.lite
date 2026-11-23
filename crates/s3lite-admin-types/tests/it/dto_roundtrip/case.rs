use serde::de::{DeserializeOwned, Deserializer, Visitor};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) type Case = (&'static str, fn() -> Result<usize, String>);
