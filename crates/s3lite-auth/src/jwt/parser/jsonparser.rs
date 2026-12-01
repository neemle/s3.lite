use anyhow::bail;
use crate::prelude::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    NotExist,
    String,
    Number,
    Object,
    Array,
    Boolean,
    Null,
    Unknown,
}

fn vtype(value: &serde_json::Value) -> ValueType {
    match value {
        serde_json::Value::Null => ValueType::Null,
        serde_json::Value::Bool(_) => ValueType::Boolean,
        serde_json::Value::Number(_) => ValueType::Number,
        serde_json::Value::String(_) => ValueType::String,
        serde_json::Value::Array(_) => ValueType::Array,
        serde_json::Value::Object(_) => ValueType::Object,
    }
}

// value passed to callback: string contents for strings (already unescaped), raw JSON otherwise.
pub fn object_each<F>(data: &[u8], mut callback: F) -> Result<()>
where
    F: FnMut(&[u8], &[u8], ValueType, usize) -> Result<()>,
{
    let parsed: serde_json::Value = serde_json::from_slice(data)?;
    let serde_json::Value::Object(object) = parsed else {
        bail!("Value is not an object")
    };
    for (k, val) in object.iter() {
        let kind = vtype(val);
        let raw: Vec<u8> = match val {
            serde_json::Value::String(text) => text.as_bytes().to_vec(),
            other => serde_json::to_vec(other).unwrap_or_default(),
        };
        callback(k.as_bytes(), &raw, kind, 0)?;
    }
    Ok(())
}

pub fn parse_string(bytes: &[u8]) -> Result<String> {
    Ok(String::from_utf8(bytes.to_vec())?)
}

pub fn parse_int(bytes: &[u8]) -> Result<i64> {
    let text = std::str::from_utf8(bytes)?;
    Ok(text.parse::<i64>()?)
}

pub fn get_value(data: &[u8], key: &str) -> Result<(Vec<u8>, ValueType, usize)> {
    let parsed: serde_json::Value = serde_json::from_slice(data)?;
    match parsed.get(key) {
        None => bail!("Key path not found"),
        Some(val) => {
            let raw: Vec<u8> = match val {
                serde_json::Value::String(text) => text.as_bytes().to_vec(),
                other => serde_json::to_vec(other).unwrap_or_default(),
            };
            Ok((raw, vtype(val), 0))
        }
    }
}
#[cfg(test)]
#[path = "jsonparser_tests.rs"]
mod jsonparser_tests;
