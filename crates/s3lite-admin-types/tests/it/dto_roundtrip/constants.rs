use serde::de::{DeserializeOwned, Deserializer, Visitor};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) const CANDIDATES: [&str; 14] = [
    "{}", "\"x\"", "\"AAAA\"", "1", "true", "[\"x\"]", "[1]", "[{}]", "[true]", "{\"k\":\"x\"}", "{\"k\":1}", "{\"k\":{}}", "{\"k\":true}", "{\"k\":[\"x\"]}",
];
