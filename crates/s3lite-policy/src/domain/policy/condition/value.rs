//! Value and ValueSet (value.go, valueset.go).
use super::*;
use serde::de::Deserializer;
use serde::ser::Serializer;

/// getValuesByKey - resolves the request values of a condition key: the key's Name first, then its canonical MIME form.
pub fn getValuesByKey(m: &HashMap<String, Vec<String>>, key: &Key) -> Vec<String> {
    let name = key.Name();
    if let Some(values) = m.get(&name) {
        return values.clone();
    }
    m.get(&canonical_header_key(&name)).cloned().unwrap_or_default()
}

/// path2BucketAndObject - splits an incoming path into bucket and object components.
pub fn path2BucketAndObject(path: &str) -> (String, String) {
    let path = path.strip_prefix('/').unwrap_or(path);
    match path.split_once('/') {
        Some((b, o)) => (b.to_string(), o.to_string()),
        None => (path.to_string(), String::new()),
    }
}

/// Value - is enum type of string, int or bool.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
}

/// NewStringValue - returns new string value.
pub fn NewStringValue(s: &str) -> Value {
    Value::Str(s.to_string())
}
/// NewIntValue - returns new int value.
pub fn NewIntValue(i: i64) -> Value {
    Value::Int(i)
}
/// NewBoolValue - returns new bool value.
pub fn NewBoolValue(b: bool) -> Value {
    Value::Bool(b)
}

impl Value {
    /// String - returns string representation of value.
    pub fn String(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
        }
    }
    /// GetString - gets stored string value.
    pub fn GetString(&self) -> Result<String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            _ => Err(anyhow!("not a string Value")),
        }
    }
    /// GetInt - gets stored int value.
    pub fn GetInt(&self) -> Result<i64> {
        match self {
            Value::Int(i) => Ok(*i),
            _ => Err(anyhow!("not a int Value")),
        }
    }
    /// GetBool - gets stored bool value.
    pub fn GetBool(&self) -> Result<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => Err(anyhow!("not a bool Value")),
        }
    }
    /// MarshalJSON - encodes the value.
    pub(crate) fn marshal(&self, out: &mut String) {
        match self {
            Value::Str(s) => marshal_string(s, out),
            Value::Int(i) => out.push_str(&i.to_string()),
            Value::Bool(b) => out.push_str(&b.to_string()),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Value {
        Value::Int(i)
    }
}

impl serde::Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Value::Str(v) => s.serialize_str(v),
            Value::Int(v) => s.serialize_i64(*v),
            Value::Bool(v) => s.serialize_bool(*v),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Value, D::Error> {
        let (node, data) = raw_node::<D>(d)?;
        decode::value_from_node(&node, &data).map_err(|e| serde::de::Error::custom(e.text()))
    }
}

/// raw_node - reads the next JSON value of a serde_json deserializer as raw text and scans it like Go.
pub(crate) fn raw_node<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<(Node, Vec<u8>), D::Error> {
    let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
    let data = raw.get().as_bytes().to_vec();
    match unmarshal_node(&data) {
        Ok(n) => Ok((n, data)),
        Err(m) => Err(serde::de::Error::custom(m)),
    }
}

/// ValueSet - unique list of values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValueSet(pub BTreeSet<Value>);

impl Deref for ValueSet {
    type Target = BTreeSet<Value>;
    fn deref(&self) -> &BTreeSet<Value> {
        &self.0
    }
}
impl DerefMut for ValueSet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Value> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a ValueSet {
    type Item = &'a Value;
    type IntoIter = std::collections::btree_set::Iter<'a, Value>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// NewValueSet - returns new value set containing given values.
pub fn NewValueSet(values: impl IntoIterator<Item = Value>) -> ValueSet {
    ValueSet(values.into_iter().collect())
}

impl ValueSet {
    /// Add - adds given value to value set.
    pub fn Add(&mut self, v: Value) {
        self.0.insert(v);
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }
    /// ToSlice converts ValueSet to a slice of Value
    pub fn ToSlice(&self) -> Vec<Value> {
        self.0.iter().cloned().collect()
    }
    /// Clone clones ValueSet structure
    pub fn Clone(&self) -> ValueSet {
        self.clone()
    }

    /// marshal - ValueSet.MarshalJSON: an empty set is an error.
    pub(crate) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if self.0.is_empty() {
            return Err("invalid value set map[]".to_string());
        }
        out.push('[');
        for (i, v) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            v.marshal(out);
        }
        out.push(']');
        Ok(())
    }
}

impl serde::Serialize for ValueSet {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut text = String::new();
        self.marshal(&mut text).map_err(serde::ser::Error::custom)?;
        let raw = serde_json::value::RawValue::from_string(text).map_err(serde::ser::Error::custom)?;
        serde::Serialize::serialize(&raw, s)
    }
}

impl<'de> serde::Deserialize<'de> for ValueSet {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<ValueSet, D::Error> {
        let (node, data) = raw_node::<D>(d)?;
        decode::valueset_from_node(&node, &data).map_err(|e| serde::de::Error::custom(e.text()))
    }
}
