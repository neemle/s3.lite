use std::time::Duration;

/// Stand-in for Go's `any` as accepted by ExpToInt64.
#[derive(Debug, Clone)]
pub enum ExpAny {
    String(String),
    Float64(f64),
    Int64(i64),
    Int(isize),
    Uint64(u64),
    Uint(usize),
    JsonNumber(String),
    Duration(Duration),
    Nil,
    Other,
}

impl From<&serde_json::Value> for ExpAny {
    fn from(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => ExpAny::Nil,
            serde_json::Value::String(text) => ExpAny::String(text.clone()),
            serde_json::Value::Number(n) => ExpAny::Float64(n.as_f64().unwrap_or(0.0)),
            _ => ExpAny::Other,
        }
    }
}
#[cfg(test)]
#[path = "exp_any_tests.rs"]
mod exp_any_tests;
