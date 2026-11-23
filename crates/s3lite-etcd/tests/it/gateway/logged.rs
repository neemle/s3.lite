use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Logged {
    pub path: String,
    pub body: Value,
}
